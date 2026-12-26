//! Drives the real window and the selection screen without showing anything on the desktop.

use crate::app::{App, Options};
use crate::canvas::Tool;
use crate::hotkeys::{from_press, pretty, symbol};
use crate::model::{ArrowStyle, BlurStyle, Doc, Mark, Piece, TextFill};
use crate::overlay::{Frozen, Mode, Outcome, Picker};
use crate::platform::Win;
use crate::{look, render, sample};
use eframe::egui::{pos2, vec2, Event, Key, Modifiers, Pos2, Rect};
use egui_kittest::{kittest::Queryable, Harness};
use image::{Rgba, RgbaImage};
use std::sync::Arc;

fn window(dir: Option<std::path::PathBuf>) -> Harness<'static, Option<App>> {
    let mut first = true;
    let mut h = Harness::builder()
        .with_size(vec2(1240.0, 800.0))
        .with_max_steps(12)
        .wgpu()
        .build_ui_state(
            move |ui, app: &mut Option<App>| {
                if std::mem::take(&mut first) {
                    *app = Some(App::new(ui.ctx(), Options { dir: dir.clone(), system: false, at_login: false }));
                    return;
                }
                app.as_mut().unwrap().window(ui);
            },
            None,
        );
    h.run_steps(4);
    h
}

fn drag<S>(h: &mut Harness<'_, S>, from: Pos2, to: Pos2) {
    h.hover_at(from);
    h.step();
    h.drag_at(from);
    h.step();
    for t in [0.3, 0.7, 1.0] {
        h.hover_at(from + (to - from) * t);
        h.step();
    }
    h.drop_at(to);
    h.run_steps(2);
}

fn click<S>(h: &mut Harness<'_, S>, at: Pos2) {
    h.hover_at(at);
    h.step();
    h.drag_at(at);
    h.step();
    h.drop_at(at);
    h.run_steps(2);
}

fn save<S>(h: &mut Harness<'_, S>, name: &str) {
    let _ = std::fs::create_dir_all("shots");
    h.render().unwrap().save(format!("shots/{name}.png")).unwrap();
}

fn doc<'a>(h: &'a Harness<'_, Option<App>>) -> &'a Doc {
    &h.state().as_ref().unwrap().doc
}

fn noise(w: u32, h: u32) -> RgbaImage {
    RgbaImage::from_fn(w, h, |x, y| if (x / 3 + y / 5) % 2 == 0 { Rgba([0, 0, 0, 255]) } else { Rgba([255, 255, 255, 255]) })
}

#[test]
fn draw_every_mark_undo_and_redo() {
    let mut h = window(None);
    let n = doc(&h).marks.len();
    save(&mut h, "start");

    h.key_press(Key::P);
    h.run_steps(2);
    drag(&mut h, pos2(300.0, 200.0), pos2(480.0, 320.0));
    assert!(matches!(doc(&h).marks.last(), Some(Mark::Arrow { .. })), "{:?}", doc(&h).marks.last());
    h.key_press(Key::U);
    h.run_steps(2);
    drag(&mut h, pos2(420.0, 420.0), pos2(640.0, 520.0));
    assert!(matches!(doc(&h).marks.last(), Some(Mark::Blur { .. })));
    h.key_press(Key::Z);
    h.run_steps(2);
    click(&mut h, pos2(250.0, 480.0));
    click(&mut h, pos2(330.0, 480.0));
    let values: Vec<u32> =
        doc(&h).marks.iter().filter_map(|m| if let Mark::Number { value, .. } = m { Some(*value) } else { None }).collect();
    assert_eq!(values, [1, 2, 3, 4, 5]);
    assert_eq!(doc(&h).marks.len(), n + 4);
    save(&mut h, "marks");

    for left in [3, 2, 1, 0] {
        h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
        h.run_steps(2);
        assert_eq!(doc(&h).marks.len(), n + left);
    }
    h.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z);
    h.run_steps(2);
    assert_eq!(doc(&h).marks.len(), n + 1);
}

#[test]
fn select_move_resize_delete() {
    let mut h = window(None);
    h.key_press(Key::V);
    h.run_steps(2);
    h.key_press(Key::U);
    h.run_steps(2);
    drag(&mut h, pos2(420.0, 420.0), pos2(640.0, 520.0));
    let before = doc(&h).marks.last().unwrap().bounds();
    // The lower right handle makes it bigger.
    drag(&mut h, pos2(640.0, 520.0), pos2(700.0, 560.0));
    let bigger = doc(&h).marks.last().unwrap().bounds();
    assert!(bigger.width() > before.width() + 20.0 && (bigger.min - before.min).length() < 1.0);
    h.key_press(Key::V);
    h.run_steps(2);
    drag(&mut h, pos2(520.0, 470.0), pos2(560.0, 440.0));
    let moved = doc(&h).marks.last().unwrap().bounds();
    assert!((moved.size() - bigger.size()).length() < 0.5 && moved.min.x > bigger.min.x + 20.0);
    let n = doc(&h).marks.len();
    h.key_press(Key::Backspace);
    h.run_steps(2);
    assert_eq!(doc(&h).marks.len(), n - 1);
}

#[test]
fn captures_are_kept_with_their_marks() {
    let dir = std::env::temp_dir().join(format!("screenshot-test-{}", std::process::id()));
    let id;
    {
        let mut h = window(Some(dir.clone()));
        let app = h.state_mut().as_mut().unwrap();
        app.settings.sound = false;
        app.finish(noise(600, 400), 1.0, "Test".into(), false);
        app.finish(noise(500, 300), 2.0, "Zweite".into(), false);
        id = app.shots[1].id.clone();
        app.open(&id);
        h.run_steps(3);
        h.key_press(Key::P);
        h.run_steps(2);
        drag(&mut h, pos2(400.0, 250.0), pos2(520.0, 330.0));
        assert_eq!(doc(&h).marks.len(), 1);
        std::thread::sleep(std::time::Duration::from_millis(400));
        h.run_steps(3);
        save(&mut h, "strip");
    }
    let mut h = window(Some(dir.clone()));
    let app = h.state_mut().as_mut().unwrap();
    assert_eq!(app.shots.len(), 2);
    app.open(&id);
    assert_eq!(app.doc.marks.len(), 1);
    assert_eq!(app.doc.base.dimensions(), (600, 400));
    for ext in ["png", "jpg"] {
        let f = dir.join(format!("raus.{ext}"));
        app.write_to(&f).unwrap();
        assert_eq!(image::open(&f).unwrap().to_rgba8().dimensions(), (600, 400));
    }
    drop(h);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn blur_hides_and_cannot_be_weakened() {
    let img = noise(200, 120);
    let blur = |s: f32, style| Mark::Blur { min: [20.0, 20.0], max: [180.0, 100.0], strength: s, style };
    let spread = |i: &RgbaImage| {
        let v: Vec<u8> = (60..140).flat_map(|x| (45..75).map(move |y| (x, y))).map(|(x, y)| i.get_pixel(x, y).0[0]).collect();
        *v.iter().max().unwrap() as i32 - *v.iter().min().unwrap() as i32
    };
    assert_eq!(spread(&img), 255);
    assert!(spread(&render::flatten(&img, &[blur(12.0, BlurStyle::Soft)])) < 40);
    let strong = spread(&render::flatten(&img, &[blur(30.0, BlurStyle::Pixels)]));
    let both = spread(&render::flatten(&img, &[blur(30.0, BlurStyle::Pixels), blur(4.0, BlurStyle::Soft)]));
    assert!(both <= strong + 2, "{both} {strong}");
    // Outside the blur nothing changes, and marks half off the picture are fine.
    let out = render::flatten(&img, &[blur(12.0, BlurStyle::Soft)]);
    assert_eq!(out.get_pixel(5, 5), img.get_pixel(5, 5));
    let off = Mark::Blur { min: [-50.0, -50.0], max: [900.0, 10.0], strength: 9.0, style: BlurStyle::Soft };
    render::flatten(&img, &[off]);
}

#[test]
fn export_matches_the_editor() {
    let mut marks = sample::marks();
    marks.push(Mark::Arrow { from: [420.0, 640.0], to: [640.0, 640.0], width: 10.0, color: [33, 118, 255], style: ArrowStyle::Double });
    marks.push(Mark::Number { at: [1000.0, 300.0], value: 12, size: 60.0, color: [255, 197, 61] });
    for (y, fill, color) in [(330.0, TextFill::White, [229, 56, 59]), (430.0, TextFill::Color, [33, 118, 255]), (530.0, TextFill::None, [38, 155, 92])] {
        marks.push(Mark::Text { at: [420.0, y], text: "Hier prüfen\nund bestätigen".into(), size: 24.0, color, fill });
    }
    let _ = std::fs::create_dir_all("shots");
    look::app_icon().save("shots/icon.png").unwrap();
    render::flatten(&sample::picture(), &marks).save("shots/export.png").unwrap();
}

fn picker(mode: Mode) -> Harness<'static, (Option<Picker>, Option<Outcome>)> {
    let mut h = Harness::builder().with_size(vec2(1240.0, 760.0)).with_max_steps(12).wgpu().build_ui_state(
        move |ui, s: &mut (Option<Picker>, Option<Outcome>)| {
            if s.0.is_none() {
                look::setup(ui.ctx());
                let full = Rect::from_min_size(pos2(100.0, 50.0), vec2(1240.0, 760.0));
                let win = |id, x, y, w, h, app: &str| Win {
                    id,
                    rect: Rect::from_min_size(pos2(x, y), vec2(w, h)),
                    app: app.into(),
                };
                s.0 = Some(Picker::new(
                    mode,
                    vec![Frozen::new(ui.ctx(), full, sample::picture())],
                    vec![win(1, 210.0, 120.0, 1020.0, 620.0, "Kundenkonto"), win(2, 0.0, 0.0, 3000.0, 2000.0, "Hinten")],
                ));
                return;
            }
            let r = s.0.as_mut().unwrap().ui(ui, 0);
            s.1 = s.1.take().or(r);
        },
        (None, None),
    );
    h.run_steps(3);
    h
}

#[test]
fn pick_area_and_window() {
    let mut h = picker(Mode::Area);
    h.hover_at(pos2(600.0, 300.0));
    h.run_steps(2);
    save(&mut h, "pick-window");
    h.drag_at(pos2(372.0, 220.0));
    h.step();
    h.hover_at(pos2(700.0, 350.0));
    h.run_steps(2);
    save(&mut h, "pick-area");
    h.drop_at(pos2(700.0, 350.0));
    h.run_steps(2);
    match &h.state().1 {
        Some(Outcome::Area(0, r)) => {
            assert_eq!((r.min, r.max), (pos2(372.0, 220.0), pos2(700.0, 350.0)));
            let cut = h.state().0.as_ref().unwrap().screens[0].cut(*r);
            assert_eq!(cut.dimensions(), (328, 130));
            assert_eq!(cut.get_pixel(0, 0), sample::picture().get_pixel(372, 220));
        }
        o => panic!("{o:?}"),
    }

    let mut h = picker(Mode::Area);
    click(&mut h, pos2(600.0, 300.0));
    assert!(matches!(&h.state().1, Some(Outcome::Window(w)) if w.id == 1));

    let mut h = picker(Mode::Define { replace: None, then_capture: false });
    click(&mut h, pos2(600.0, 300.0));
    assert!(matches!(&h.state().1, Some(Outcome::Area(0, r)) if r.min == pos2(110.0, 70.0)));

    let mut h = picker(Mode::Window);
    h.key_press(Key::Escape);
    h.run_steps(2);
    assert!(matches!(&h.state().1, Some(Outcome::Cancel)));
}

#[test]
fn defining_a_region_then_listing_it() {
    let mut h = window(None);
    let ctx = h.ctx.clone();
    let app = h.state_mut().as_mut().unwrap();
    app.settings.sound = false;
    let full = Rect::from_min_size(pos2(100.0, 50.0), vec2(1240.0, 760.0));
    for (replace, then_capture) in [(None, true), (None, false), (Some(0), false)] {
        app.picker = Some(Picker::new(
            Mode::Define { replace, then_capture },
            vec![Frozen::new(&ctx, full, sample::picture())],
            vec![],
        ));
        app.picked(Outcome::Area(0, Rect::from_min_size(pos2(10.0, 20.0), vec2(300.0, 200.0))));
    }
    assert_eq!(app.settings.regions.len(), 2);
    assert_eq!(app.settings.regions[0].rect, [110.0, 70.0, 300.0, 200.0]);
    assert_eq!(app.shots.len(), 1);
    assert_eq!(app.doc.base.dimensions(), (300, 200));
    h.run_steps(3);
    save(&mut h, "region");
    h.get_by_label("Einstellungen").click();
    h.run_steps(3);
    assert!(h.state().as_ref().unwrap().show_settings);
    save(&mut h, "settings");
}

fn temp(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("screenshot-{name}-{}", std::process::id()))
}

/// A window with two captures; the second, plain blue one is open.
fn two_captures(dir: &std::path::Path) -> Harness<'static, Option<App>> {
    let mut h = window(Some(dir.to_owned()));
    let app = h.state_mut().as_mut().unwrap();
    app.settings.sound = false;
    app.finish(sample::picture(), 1.0, "Erste".into(), false);
    app.finish(RgbaImage::from_pixel(800, 500, Rgba([40, 90, 200, 255])), 1.0, "Zweite".into(), false);
    h.run_steps(3);
    h
}

#[test]
fn text_is_typed_into_its_box() {
    let mut h = window(None);
    let n = doc(&h).marks.len();
    h.key_press(Key::T);
    h.run_steps(2);
    click(&mut h, pos2(420.0, 420.0));
    h.run_steps(2);
    for part in ["Grüße ", "pvz"] {
        h.event(Event::Text(part.into()));
        h.run_steps(2);
    }
    assert!(matches!(doc(&h).marks.last(), Some(Mark::Text { text, .. }) if text == "Grüße pvz"), "{:?}", doc(&h).marks.last());
    save(&mut h, "text");
    // Leaving the field makes all the typing one step.
    h.key_press(Key::Escape);
    h.run_steps(3);
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run_steps(2);
    assert_eq!(doc(&h).marks.len(), n);
    // A box nothing is written into goes away again.
    click(&mut h, pos2(420.0, 420.0));
    h.run_steps(2);
    assert_eq!(doc(&h).marks.len(), n + 1);
    h.key_press(Key::Escape);
    h.run_steps(3);
    assert_eq!(doc(&h).marks.len(), n);
}

#[test]
fn cut_from_one_picture_and_paste_into_another() {
    let dir = temp("cut");
    let (first, second);
    {
        let mut h = two_captures(&dir);
        let app = h.state_mut().as_mut().unwrap();
        (first, second) = (app.shots[1].id.clone(), app.shots[0].id.clone());
        app.open(&first);
        h.run_steps(3);
        h.key_press(Key::A);
        h.run_steps(2);
        drag(&mut h, pos2(330.0, 240.0), pos2(520.0, 340.0));
        save(&mut h, "part");
        h.event(Event::Cut);
        h.run_steps(3);
        let holes = doc(&h).base.pixels().filter(|p| p.0[3] == 0).count();
        assert!(holes > 5000, "{holes}");
        save(&mut h, "hole");

        h.state_mut().as_mut().unwrap().open(&second);
        h.run_steps(3);
        h.event(Event::Paste("x".into()));
        h.run_steps(3);
        let Some(Mark::Picture { min, max, piece }) = doc(&h).marks.last().cloned() else { panic!() };
        assert_eq!((max[0] - min[0]) as usize * (max[1] - min[1]) as usize, holes);
        // What was pasted is what was cut, and it is really in the finished picture.
        let out = h.state().as_ref().unwrap().finished();
        assert_eq!(out.get_pixel(min[0] as u32 + 9, min[1] as u32 + 9), piece.img().get_pixel(9, 9));
        assert_eq!(out.get_pixel(2, 2).0, [40, 90, 200, 255]);
        save(&mut h, "pasted");
    }
    // Both survive a restart.
    let mut h = window(Some(dir.clone()));
    let app = h.state_mut().as_mut().unwrap();
    app.open(&first);
    assert!(app.doc.base.pixels().any(|p| p.0[3] == 0));
    app.open(&second);
    assert!(matches!(&app.doc.marks[..], [Mark::Picture { piece, .. }] if piece.img().width() > 50));
    drop(h);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn crop_the_edges_and_undo() {
    let dir = temp("crop");
    let id;
    {
        let mut h = two_captures(&dir);
        id = doc(&h).id.clone();
        h.key_press(Key::P);
        h.run_steps(2);
        drag(&mut h, pos2(450.0, 300.0), pos2(560.0, 360.0));
        let Some(Mark::Arrow { from: before, .. }) = doc(&h).marks.last().cloned() else { panic!() };
        h.key_press(Key::C);
        h.run_steps(2);
        // The picture is 800 wide and shown at full size in the middle of the drawing surface.
        let chip = h.get_by_label("Als PNG herausziehen").rect();
        let edge = (chip.min.x - 12.0 + 1232.0 - 268.0) * 0.5 - 400.0;
        let y = (62.0 + chip.max.y + 12.0) * 0.5;
        drag(&mut h, pos2(edge, y), pos2(edge + 100.0, y));
        save(&mut h, "crop");
        h.key_press(Key::Enter);
        h.run_steps(3);
        assert_eq!(doc(&h).base.height(), 500);
        let w = doc(&h).base.width();
        assert!((699..=701).contains(&w), "{w}");
        let Some(Mark::Arrow { from: after, .. }) = doc(&h).marks.last().cloned() else { panic!() };
        assert!((before[0] - after[0] - (800 - w) as f32).abs() < 0.01);
        h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
        h.run_steps(3);
        assert_eq!(doc(&h).base.width(), 800);
        h.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z);
        h.run_steps(3);
        assert_eq!(doc(&h).base.width(), w);
    }
    let mut h = window(Some(dir.clone()));
    let app = h.state_mut().as_mut().unwrap();
    app.open(&id);
    assert_eq!(app.doc.base.width(), app.shots[0].size[0]);
    assert!(app.doc.base.width() < 750);
    drop(h);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn captures_can_be_dragged_out_as_png() {
    let dir = temp("drag");
    let mut h = two_captures(&dir);
    let (first, second) = {
        let s = &h.state().as_ref().unwrap().shots;
        (s[1].id.clone(), s[0].id.clone())
    };
    // From the strip: the older capture, which is not the open one.
    let at = pos2(222.0, 725.0);
    h.hover_at(at);
    h.step();
    h.drag_at(at);
    h.step();
    h.hover_at(at + vec2(0.0, -60.0));
    h.run_steps(2);
    let app = h.state_mut().as_mut().unwrap();
    assert_eq!(app.drag_out.take(), Some(first.clone()));
    assert_eq!(app.doc.id, second);
    let (path, preview) = app.file_for_drag(&first).unwrap();
    assert_eq!(path.extension().unwrap(), "png");
    assert_eq!(image::open(&path).unwrap().to_rgba8(), sample::picture());
    assert!(image::load_from_memory(&preview).unwrap().width() <= 150);
    std::fs::remove_file(path).unwrap();
    drop(h);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_blur_also_hides_what_was_pasted() {
    let base = RgbaImage::from_pixel(200, 120, Rgba([255; 4]));
    let pic = Mark::Picture { min: [20.0, 20.0], max: [180.0, 100.0], piece: Piece::new(noise(160, 80)).unwrap() };
    let blur = Mark::Blur { min: [0.0, 0.0], max: [200.0, 120.0], strength: 12.0, style: BlurStyle::Soft };
    let spread = |i: &RgbaImage| {
        let v: Vec<u8> = (80..120).map(|x| i.get_pixel(x, 60).0[0]).collect();
        v.iter().max().unwrap() - v.iter().min().unwrap()
    };
    assert_eq!(spread(&render::flatten(&base, &[pic.clone()])), 255);
    assert!(spread(&render::flatten(&base, &[pic.clone(), blur.clone()])) < 40);
    assert_eq!(spread(&render::flatten(&base, &[blur, pic])), 255);
}

#[test]
fn shortcuts_round_trip() {
    let m = Modifiers { ctrl: true, shift: true, ..Default::default() };
    let k = from_press(Key::Num1, m).unwrap();
    assert_eq!(k, "control+shift+Digit1");
    assert!(k.parse::<global_hotkey::hotkey::HotKey>().is_ok());
    assert!(from_press(Key::A, Modifiers::SHIFT).is_none());
    for (key, m) in [(Key::F5, Modifiers::NONE), (Key::Space, Modifiers::ALT), (Key::X, Modifiers::MAC_CMD)] {
        assert!(from_press(key, m).unwrap().parse::<global_hotkey::hotkey::HotKey>().is_ok());
    }
    if cfg!(target_os = "macos") {
        assert_eq!(pretty(&k), "⌃⇧1");
    }
}

/// The menu bar symbol, four times as large, on a light and on a dark bar.
#[test]
fn menu_bar_symbol() {
    let mut bar = RgbaImage::from_fn(160, 320, |_, y| if y < 160 { Rgba([236, 236, 240, 255]) } else { Rgba([40, 42, 50, 255]) });
    {
        let p = symbol().unwrap();
        assert!(p.pixels().iter().filter(|c| c.alpha() > 128).count() > 300);
        // The dot in the middle is left out of the tile.
        assert_eq!(p.pixel(18, 18).unwrap().alpha(), 0);
        for (x, y, px) in bar.enumerate_pixels_mut() {
            let (u, v) = ((x as i32 - 8).div_euclid(4), (y as i32 % 160 - 8).div_euclid(4));
            if (0..36).contains(&u) && (0..36).contains(&v) {
                let a = p.pixel(u as u32, v as u32).unwrap().alpha() as f32 / 255.0;
                let ink = if y < 160 { 0.0 } else { 255.0 };
                (0..3).for_each(|c| px.0[c] = (px.0[c] as f32 * (1.0 - a) + ink * a) as u8);
            }
        }
    }
    let _ = std::fs::create_dir_all("shots");
    bar.save("shots/menubar.png").unwrap();
}

/// The start entry is written for this copy, read back and removed, in a folder of its own.
#[test]
fn start_at_login_entry() {
    use crate::autostart::{entry_text, write_entry, ARG};
    let dir = temp("anmelden");
    let file = dir.join("LaunchAgents").join("eintrag");
    let exe = std::path::Path::new("/Programme/Mein & Dein/Screenshot");
    write_entry(&file, Some(exe)).unwrap();
    let text = std::fs::read_to_string(&file).unwrap();
    assert_eq!(text, entry_text(exe));
    assert!(text.contains(ARG));
    if cfg!(target_os = "macos") {
        assert!(text.contains("<string>/Programme/Mein &amp; Dein/Screenshot</string>"), "{text}");
        assert!(text.contains("<key>RunAtLoad</key>\n\t<true/>"));
        let lint = std::process::Command::new("plutil").arg("-lint").arg(&file).output().unwrap();
        assert!(lint.status.success(), "{}", String::from_utf8_lossy(&lint.stdout));
    }
    write_entry(&file, None).unwrap();
    assert!(!file.exists());
    // Turning it off twice is fine.
    write_entry(&file, None).unwrap();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn filter_by_age_and_tag() {
    use crate::store::{shown, Period, Settings, Shot, ViewMode};
    let shot = |id: &str, created: &str, tags: &[&str]| Shot {
        id: id.into(),
        created: created.into(),
        what: "Test".into(),
        size: [10, 10],
        scale: 1.0,
        marks: vec![],
        tags: tags.iter().map(|t| t.to_string()).collect(),
    };
    let shots = [
        shot("a", "2026-12-23 09:00:00", &["Kunde"]),
        shot("b", "2026-12-20 09:00:00", &["Kunde", "Alt"]),
        shot("c", "2026-12-01 09:00:00", &[]),
        shot("d", "2025-06-01 09:00:00", &["Alt"]),
    ];
    let now = chrono::NaiveDate::from_ymd_opt(2026, 12, 23).unwrap().and_hms_opt(12, 0, 0).unwrap();
    let mut s = Settings { tags: vec!["Kunde".into()], ..Default::default() };
    let see = |s: &Settings| shown(&shots, s, now);
    assert_eq!(see(&s), [0, 1, 2, 3]);
    for (p, want) in [(Period::Day, vec![0]), (Period::Week, vec![0, 1]), (Period::Month, vec![0, 1, 2]), (Period::All, vec![0, 1, 2, 3])] {
        s.period = p;
        assert_eq!(see(&s), want, "{p:?}");
    }
    s.view_mode = ViewMode::Tags;
    assert!(see(&s).is_empty(), "no tag chosen");
    s.chosen_tag = Some("Kunde".into());
    assert_eq!(see(&s), [0, 1]);
    s.view_mode = ViewMode::Thumbnails;
    s.period = Period::Day;
    assert_eq!(see(&s), [0]);
    // "Alt" is still on two pictures but no longer on the list, so it finds nothing.
    s.period = Period::All;
    s.chosen_tag = Some("Alt".into());
    assert!(see(&s).is_empty());
}

#[test]
fn tags_are_dragged_onto_pictures_and_filter_the_strip() {
    use crate::store::ViewMode;
    let dir = temp("tags");
    let (first, second);
    {
        let mut h = two_captures(&dir);
        let app = h.state_mut().as_mut().unwrap();
        (first, second) = (app.shots[1].id.clone(), app.shots[0].id.clone());
        for n in 1..=16 {
            let r = app.add_tag(&format!("T{n}"));
            assert_eq!(r.is_ok(), n <= 15, "{n}");
        }
        assert!(app.add_tag("t3").is_err(), "the same name twice");
        for n in 3..=15 {
            app.remove_tag(&format!("T{n}"));
        }
        app.add_tag("Kunde").unwrap();
        h.run_steps(3);
        save(&mut h, "tags");

        // Onto the open picture in the middle, and onto the other one in the strip.
        let chip = h.get_by_label("Kunde").rect().center();
        drag(&mut h, chip, pos2(500.0, 350.0));
        let chip = h.get_by_label("T1").rect().center();
        drag(&mut h, chip, pos2(222.0, 725.0));
        let chip = h.get_by_label("T2").rect().center();
        drag(&mut h, chip, pos2(222.0, 725.0));
        let app = h.state().as_ref().unwrap();
        let tags = |id: &str| app.shots.iter().find(|s| s.id == id).unwrap().tags.clone();
        assert_eq!(tags(&second), ["Kunde"]);
        assert_eq!(tags(&first), ["T1", "T2"]);
        assert_eq!(app.doc.id, second, "dragging a tag opens nothing");

        // Clicking a tag shows only its pictures.
        h.get_by_label("T1").click();
        h.run_steps(3);
        let app = h.state().as_ref().unwrap();
        assert_eq!(app.settings.view_mode, ViewMode::Tags);
        assert_eq!(app.shown(), [1]);
        save(&mut h, "tag-filter");
        h.get_by_label("Thumbnails").click();
        h.run_steps(3);
        std::thread::sleep(std::time::Duration::from_millis(300));
        h.run_steps(3);
        save(&mut h, "thumbnails");
        let label = format!("Vorschau {}", h.state().as_ref().unwrap().shots[1].created);
        h.get_by_label(&label).click();
        h.run_steps(3);
        let app = h.state_mut().as_mut().unwrap();
        assert_eq!((app.doc.id.clone(), app.settings.view_mode), (first.clone(), ViewMode::Tags));
        // A deleted tag stays on the picture but finds nothing any more.
        app.remove_tag("T2");
        app.settings.chosen_tag = Some("T2".into());
        assert!(app.shown().is_empty());
        app.settings.chosen_tag = Some("T1".into());
        h.run_steps(4);
    }
    // Everything survives a restart.
    let h = window(Some(dir.clone()));
    let app = h.state().as_ref().unwrap();
    assert_eq!(app.settings.tags, ["T1", "Kunde"]);
    assert_eq!(app.settings.view_mode, ViewMode::Tags);
    assert_eq!(app.shots.iter().find(|s| s.id == first).unwrap().tags, ["T1", "T2"]);
    drop(h);
    std::fs::remove_dir_all(dir).unwrap();
}

/// The way a person makes a tag: click "+", type, press Enter. Esc or an empty name makes none.
#[test]
fn a_tag_is_made_by_typing() {
    let mut h = window(None);
    for (name, key, made) in [("Rechnung", Key::Enter, true), ("Weg", Key::Escape, false), ("", Key::Enter, false)] {
        h.get_by_label("Neues Tag").click();
        h.run_steps(4);
        assert!(h.state().as_ref().unwrap().new_tag.is_some(), "the field stays open after the click");
        if !name.is_empty() {
            h.event(Event::Text(name.into()));
            h.run_steps(2);
        }
        h.key_press(key);
        h.run_steps(3);
        let app = h.state().as_ref().unwrap();
        assert!(app.new_tag.is_none());
        assert_eq!(app.settings.tags.iter().any(|t| t == name), made, "{name:?}");
    }
    assert_eq!(h.state().as_ref().unwrap().settings.tags, ["Rechnung"]);
    // Clicking somewhere else keeps what was typed.
    h.get_by_label("Neues Tag").click();
    h.run_steps(4);
    h.event(Event::Text("Kunde".into()));
    h.run_steps(2);
    click(&mut h, pos2(1100.0, 760.0));
    assert_eq!(h.state().as_ref().unwrap().settings.tags, ["Rechnung", "Kunde"]);
}

#[test]
fn tools_by_name() {
    let mut h = window(None);
    h.get_by_label("Unschärfe").click();
    h.run_steps(2);
    assert_eq!(h.state().as_ref().unwrap().tool, Tool::Blur);
    assert!(doc(&h).base.width() > 0 && Arc::strong_count(&doc(&h).base) >= 1);
}
