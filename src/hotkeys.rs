//! Shortcuts that work in every program, and the program's symbol in the menu bar.

use eframe::egui::{self, Key, Modifiers};
use global_hotkey::{hotkey::HotKey, GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use std::collections::HashMap;
use std::str::FromStr;
use std::sync::{mpsc::Sender, Arc, Mutex};
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Action {
    Area,
    Window,
    Screen,
    Region,
    Show,
    Quit,
    /// Esc while something is being picked.
    Cancel,
}

/// The four ways to capture, in the order of the settings.
pub const CAPTURES: [(Action, &str); 4] = [
    (Action::Area, "Bereich"),
    (Action::Window, "Fenster"),
    (Action::Screen, "Bildschirm"),
    (Action::Region, "Fester Bereich"),
];

pub struct Hotkeys {
    manager: Option<GlobalHotKeyManager>,
    active: Vec<HotKey>,
    escape: Option<HotKey>,
    ids: Arc<Mutex<HashMap<u32, Action>>>,
    /// What went wrong with each shortcut, if anything.
    pub errors: [Option<String>; 4],
}

impl Hotkeys {
    pub fn new(tx: Sender<Action>, ctx: egui::Context) -> Self {
        let ids: Arc<Mutex<HashMap<u32, Action>>> = Default::default();
        let known = ids.clone();
        GlobalHotKeyEvent::set_event_handler(Some(move |e: GlobalHotKeyEvent| {
            if e.state() == HotKeyState::Pressed {
                if let Some(a) = known.lock().ok().and_then(|m| m.get(&e.id()).copied()) {
                    let _ = tx.send(a);
                    ctx.request_repaint();
                }
            }
        }));
        Self { manager: GlobalHotKeyManager::new().ok(), active: vec![], escape: None, ids, errors: Default::default() }
    }

    pub fn clear(&mut self) {
        if let Some(m) = &self.manager {
            let _ = m.unregister_all(&self.active);
        }
        self.active.clear();
        if let Ok(mut i) = self.ids.lock() {
            i.clear();
        }
    }

    /// Catches Esc system-wide while picking, in case macOS keeps another program in front.
    pub fn catch_escape(&mut self, on: bool) {
        let Some(m) = &self.manager else { return };
        if on && self.escape.is_none() {
            let hk = HotKey::new(None, global_hotkey::hotkey::Code::Escape);
            if m.register(hk).is_ok() {
                self.escape = Some(hk);
                if let Ok(mut ids) = self.ids.lock() {
                    ids.insert(hk.id(), Action::Cancel);
                }
            }
        } else if !on {
            if let Some(hk) = self.escape.take() {
                let _ = m.unregister(hk);
            }
        }
    }

    pub fn apply(&mut self, keys: &[String; 4]) {
        self.clear();
        self.errors = Default::default();
        let Some(m) = &self.manager else { return };
        for (i, k) in keys.iter().enumerate().filter(|(_, k)| !k.is_empty()) {
            let hk = match HotKey::from_str(k) {
                Ok(h) => h,
                Err(_) => {
                    self.errors[i] = Some("Diese Taste geht nicht.".into());
                    continue;
                }
            };
            if self.active.iter().any(|h| h.id() == hk.id()) {
                self.errors[i] = Some("Schon weiter oben vergeben.".into());
            } else if m.register(hk).is_err() {
                self.errors[i] = Some("Wird schon von einem anderen Programm benutzt.".into());
            } else {
                self.active.push(hk);
                if let Ok(mut ids) = self.ids.lock() {
                    ids.insert(hk.id(), CAPTURES[i].0);
                }
            }
        }
    }
}

/// The stored form of a key press, or None if it wouldn't make a good shortcut.
pub fn from_press(key: Key, m: Modifiers) -> Option<String> {
    let name = key.name();
    let is_f = name.len() > 1 && name.starts_with('F') && name[1..].parse::<u8>().is_ok();
    let code = match name {
        n if n.len() == 1 && n.as_bytes()[0].is_ascii_digit() => format!("Digit{n}"),
        n if n.len() == 1 && n.as_bytes()[0].is_ascii_uppercase() => format!("Key{n}"),
        n if is_f => n.to_owned(),
        "Space" => "Space".into(),
        _ => return None,
    };
    if !(m.ctrl || m.alt || m.mac_cmd || m.command || is_f) {
        return None;
    }
    let mut s = String::new();
    for (on, n) in [(m.ctrl, "control+"), (m.alt, "alt+"), (m.shift, "shift+"), (m.mac_cmd, "super+")] {
        if on {
            s += n;
        }
    }
    Some(s + &code)
}

/// "control+shift+Digit1" as people read it.
pub fn pretty(k: &str) -> String {
    let mac = cfg!(target_os = "macos");
    k.split('+')
        .map(|part| match part {
            "control" => if mac { "⌃" } else { "Strg+" }.to_owned(),
            "alt" => if mac { "⌥" } else { "Alt+" }.to_owned(),
            "shift" => if mac { "⇧" } else { "Umschalt+" }.to_owned(),
            "super" => if mac { "⌘" } else { "Win+" }.to_owned(),
            "Space" => "Leertaste".to_owned(),
            other => other.trim_start_matches("Digit").trim_start_matches("Key").to_owned(),
        })
        .collect()
}

/// What each menu entry in the menu bar does, by its name there.
/// The first four are in the order of `CAPTURES`.
const ENTRIES: [(&str, Action); 6] = [
    ("bereich", Action::Area),
    ("fenster", Action::Window),
    ("bildschirm", Action::Screen),
    ("fester-bereich", Action::Region),
    ("zeigen", Action::Show),
    ("beenden", Action::Quit),
];

fn action_of(id: &str) -> Option<Action> {
    ENTRIES.iter().find(|(n, _)| *n == id).map(|(_, a)| *a)
}

/// The program's one symbol in the menu bar; its menu has every way to capture.
pub struct Tray {
    _main: TrayIcon,
    items: Vec<MenuItem>,
}

impl Tray {
    pub fn new(tx: Sender<Action>, ctx: egui::Context, keys: &[String; 4]) -> Option<Self> {
        MenuEvent::set_event_handler(Some(move |e: MenuEvent| {
            if let Some(a) = action_of(&e.id.0) {
                let _ = tx.send(a);
                ctx.request_repaint();
            }
        }));

        let menu = Menu::new();
        let mut items = vec![];
        for (i, (_, name)) in CAPTURES.iter().enumerate() {
            let item = MenuItem::with_id(ENTRIES[i].0, label(name, &keys[i]), true, None);
            menu.append(&item).ok()?;
            items.push(item);
        }
        menu.append(&PredefinedMenuItem::separator()).ok()?;
        for (id, name) in [("zeigen", "Screenshot öffnen"), ("beenden", "Beenden")] {
            menu.append(&MenuItem::with_id(id, name, true, None)).ok()?;
        }
        let main = TrayIconBuilder::new()
            .with_id("screenshot")
            .with_menu(Box::new(menu))
            .with_tooltip("Screenshot")
            .with_icon(tray_icon()?)
            .with_icon_as_template(true)
            .build()
            .ok()?;
        Some(Self { _main: main, items })
    }

    pub fn update(&mut self, keys: &[String; 4]) {
        for (i, item) in self.items.iter().enumerate() {
            item.set_text(label(CAPTURES[i].1, &keys[i]));
        }
    }
}

fn label(name: &str, key: &str) -> String {
    if key.is_empty() {
        format!("{name} aufnehmen")
    } else {
        format!("{name} aufnehmen   {}", pretty(key))
    }
}

fn tray_icon() -> Option<Icon> {
    let p = symbol()?;
    Icon::from_rgba(p.data().to_vec(), p.width(), p.height()).ok()
}

/// The program's symbol for the menu bar: a full tile with the picture corners and a dot left
/// out of it. It is drawn in black; the system colours it to suit the menu bar.
pub fn symbol() -> Option<tiny_skia::Pixmap> {
    use tiny_skia::{BlendMode, FillRule, LineCap, LineJoin, Paint, PathBuilder, Pixmap, Stroke, Transform};
    // 20 by 20 units with 0, 0 in the middle.
    let mut px = Pixmap::new(36, 36)?;
    let t = Transform::from_scale(1.8, 1.8).post_translate(18.0, 18.0);
    let mut paint = Paint { anti_alias: true, ..Default::default() };
    paint.set_color_rgba8(0, 0, 0, 255);
    let stroke = Stroke { width: 1.7, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Default::default() };
    let mut tile = PathBuilder::new();
    crate::render::rounded(&mut tile, -9.0, -9.0, 18.0, 18.0, 5.0);
    px.fill_path(&tile.finish()?, &paint, FillRule::Winding, t, None);
    paint.blend_mode = BlendMode::DestinationOut;
    let (mut lines, mut solid) = (PathBuilder::new(), PathBuilder::new());
    for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
        lines.move_to(5.0 * sx, 2.2 * sy);
        lines.line_to(5.0 * sx, 5.0 * sy);
        lines.line_to(2.2 * sx, 5.0 * sy);
    }
    solid.push_circle(0.0, 0.0, 1.7);
    px.stroke_path(&lines.finish()?, &paint, &stroke, t, None);
    if let Some(s) = solid.finish() {
        px.fill_path(&s, &paint, FillRule::Winding, t, None);
    }
    Some(px)
}
