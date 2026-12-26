//! The program itself: takes the shortcuts, runs the captures and shows the main window.

use crate::canvas::{color_image, Canvas, Tool};
use crate::hotkeys::{self, Action, Hotkeys, Tray, CAPTURES};
use crate::look::{self, button, icon_button, named, note, segments, swatches, title, Icon, Kind};
use crate::model::{ArrowStyle, BlurStyle, Doc, Mark, TextFill};
use crate::overlay::{Frozen, Mode, Outcome, Picker};
use crate::platform;
use crate::store::{encode_png, Period, Region, Settings, Shot, Store, ViewMode, MAX_TAGS};
use crate::{render, sample};
use eframe::egui::{
    self, pos2, vec2, Align2, Color32, DragValue, FontId, Frame, Key, Margin, Modifiers, Pos2, Rect, RichText, Sense,
    Slider, Stroke, StrokeKind, TextureHandle, TextureOptions, Ui, Vec2, ViewportCommand, ViewportId,
};
use image::RgbaImage;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const TITLE: &str = "Screenshot";
const SAMPLE_ID: &str = "beispiel";

pub struct Options {
    /// Where captures and settings live; None keeps everything in memory.
    pub dir: Option<PathBuf>,
    /// Global shortcuts and the menu bar icons.
    pub system: bool,
    /// Started by the system at login: wait in the menu bar instead of showing the window.
    pub at_login: bool,
}

/// A tag being carried from the list on the right to a picture.
pub struct TagDrag(pub String);

pub struct App {
    pub settings: Settings,
    /// The name of a tag being typed, while it is.
    pub new_tag: Option<String>,
    pub store: Store,
    pub shots: Vec<Shot>,
    thumbs: HashMap<String, TextureHandle>,
    asked: HashSet<String>,
    pub doc: Doc,
    canvas: Canvas,
    pub tool: Tool,
    rx: Receiver<Action>,
    hotkeys: Option<Hotkeys>,
    tray: Option<Tray>,
    /// Since when the menu bar icons are waiting: made before macOS has finished starting the
    /// program, they end up in any order.
    tray_soon: Option<(Instant, Sender<Action>)>,
    /// Hide the window as soon as the menu bar symbol is there.
    start_hidden: bool,
    /// Whether the system starts the program at login; read from the system, not from the settings.
    pub at_login_on: bool,
    pub picker: Option<Picker>,
    toast: Option<(String, Instant)>,
    pub show_settings: bool,
    recording: Option<usize>,
    no_access: bool,
    quitting: bool,
    settings_dirty: bool,
    /// Where the fixed region being renamed is in the list.
    renaming: Option<usize>,
    /// A text box is being written into; its changes become one step when that ends.
    typing: bool,
    /// The last part copied or cut, for when the system's clipboard can't be read.
    clip: Option<RgbaImage>,
    /// The capture that is about to be dragged out of the window.
    pub drag_out: Option<String>,
    let_go: Option<Pos2>,
}

const TOOLS: [(Tool, Icon, &str, &str); 7] = [
    (Tool::Select, Icon::Select, "Auswählen", "V"),
    (Tool::Arrow, Icon::Arrow, "Pfeil", "P"),
    (Tool::Blur, Icon::Blur, "Unschärfe", "U"),
    (Tool::Number, Icon::Number, "Zahl", "Z"),
    (Tool::Text, Icon::Text, "Text", "T"),
    (Tool::Cut, Icon::Cut, "Ausschneiden", "A"),
    (Tool::Crop, Icon::Crop, "Zuschneiden", "C"),
];

fn rect_of(r: [f32; 4]) -> Rect {
    Rect::from_min_size(pos2(r[0], r[1]), vec2(r[2], r[3]))
}

impl App {
    pub fn new(ctx: &egui::Context, opts: Options) -> Self {
        look::setup(ctx);
        let c = ctx.clone();
        let store = Store::open(opts.dir, move || c.request_repaint());
        let settings = store.load_settings();
        let shots = store.list();
        let (tx, rx) = channel();
        let (mut hotkeys, mut tray_soon) = (None, None);
        if opts.system {
            let mut h = Hotkeys::new(tx.clone(), ctx.clone());
            h.apply(&settings.hotkeys);
            hotkeys = Some(h);
            tray_soon = Some((Instant::now(), tx));
            crate::autostart::follow_this_copy();
            let _ = std::fs::remove_dir_all(share_dir());
        }
        let mut app = Self {
            settings,
            new_tag: None,
            store,
            shots,
            thumbs: HashMap::new(),
            asked: HashSet::new(),
            doc: Self::sample_doc(),
            canvas: Canvas::new(),
            tool: Tool::Arrow,
            rx,
            hotkeys,
            tray: None,
            tray_soon,
            start_hidden: opts.system && opts.at_login,
            at_login_on: opts.system && crate::autostart::is_on(),
            picker: None,
            toast: None,
            show_settings: false,
            recording: None,
            no_access: opts.system && !platform::has_access(),
            quitting: false,
            settings_dirty: false,
            renaming: None,
            typing: false,
            clip: None,
            drag_out: None,
            let_go: None,
        };
        if let Some(id) = app.shots.first().map(|s| s.id.clone()) {
            app.open(&id);
        }
        app
    }

    fn sample_doc() -> Doc {
        Doc::new(SAMPLE_ID.into(), Arc::new(sample::picture()), 1.0, sample::marks())
    }

    pub fn say(&mut self, text: impl Into<String>) {
        self.toast = Some((text.into(), Instant::now()));
    }

    // ---- Capturing ----

    pub fn act(&mut self, ctx: &egui::Context, action: Action) {
        match action {
            Action::Show => return platform::show_main(TITLE),
            Action::Quit => {
                self.quitting = true;
                return ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Close);
            }
            Action::Cancel => return self.picked(Outcome::Cancel),
            _ => {}
        }
        if self.picker.is_some() {
            return;
        }
        self.no_access = !platform::has_access();
        if self.no_access {
            return platform::show_main(TITLE);
        }
        match action {
            Action::Area => self.pick(ctx, Mode::Area),
            Action::Window => self.pick(ctx, Mode::Window),
            Action::Region if self.settings.regions.is_empty() => {
                self.pick(ctx, Mode::Define { replace: None, then_capture: true })
            }
            Action::Region => self.capture_region(),
            _ => {
                let at = platform::cursor();
                let all = platform::screens();
                let Some(s) = all.iter().find(|s| s.rect.contains(at)).or(all.first()) else { return };
                match platform::grab(s.rect) {
                    Ok(img) => {
                        let scale = img.width() as f32 / s.rect.width();
                        self.finish(img, scale, "Bildschirm".into(), self.settings.open_editor)
                    }
                    Err(e) => self.failed(e),
                }
            }
        }
    }

    fn failed(&mut self, e: String) {
        self.say(format!("Das hat nicht geklappt: {e}"));
        platform::show_main(TITLE);
    }

    /// Freezes all screens and lets the person point at what they want.
    pub fn pick(&mut self, ctx: &egui::Context, mode: Mode) {
        let mut screens = vec![];
        for s in platform::screens() {
            match platform::grab(s.rect) {
                Ok(img) => screens.push(Frozen::new(ctx, s.rect, img)),
                Err(e) => return self.failed(e),
            }
        }
        let mut pk = Picker::new(mode, screens, platform::windows());
        pk.prev_app = platform::front_app();
        pk.was_hidden = platform::is_hidden();
        if pk.was_hidden {
            platform::unhide_quietly();
        }
        self.picker = Some(pk);
        if let Some(h) = &mut self.hotkeys {
            h.catch_escape(true);
        }
    }

    pub fn picked(&mut self, out: Outcome) {
        let Some(pk) = self.picker.take() else { return };
        if let Some(h) = &mut self.hotkeys {
            h.catch_escape(false);
        }
        let mut opened = false;
        match (out, pk.mode) {
            (Outcome::Cancel, _) => {}
            (Outcome::Area(i, r), Mode::Define { replace, then_capture }) => {
                let g = r.translate(pk.screens[i].rect.min.to_vec2());
                let rect = [g.min.x, g.min.y, g.width(), g.height()];
                let idx = match replace.filter(|i| *i < self.settings.regions.len()) {
                    Some(n) => {
                        self.settings.regions[n].rect = rect;
                        n
                    }
                    None => {
                        let name = format!("Bereich {}", self.settings.regions.len() + 1);
                        self.settings.regions.push(Region { name, rect });
                        self.settings.regions.len() - 1
                    }
                };
                self.settings.active_region = idx;
                self.settings_dirty = true;
                if then_capture {
                    let name = self.settings.regions[idx].name.clone();
                    opened = self.settings.region_opens_editor;
                    self.finish(pk.screens[i].cut(r), pk.screens[i].scale(), name, opened);
                } else {
                    let key = hotkeys::pretty(&self.settings.hotkeys[3]);
                    self.say(format!("Bereich gemerkt. {key} nimmt ihn jederzeit wieder auf."));
                    opened = true;
                }
            }
            (Outcome::Area(i, r), _) => {
                opened = self.settings.open_editor;
                self.finish(pk.screens[i].cut(r), pk.screens[i].scale(), "Ausschnitt".into(), opened);
            }
            (Outcome::Window(w), _) => match platform::grab_window(&w) {
                Ok(img) => {
                    opened = self.settings.open_editor;
                    let scale = img.width() as f32 / w.rect.width();
                    self.finish(img, scale, w.app.clone(), opened);
                }
                Err(e) => {
                    self.failed(e);
                    opened = true;
                }
            },
        }
        if opened {
            platform::show_main(TITLE);
        } else if pk.was_hidden {
            platform::hide_app();
        } else if let Some(pid) = pk.prev_app {
            platform::activate_app(pid);
        }
    }

    pub fn capture_region(&mut self) {
        let n = self.settings.active_region.min(self.settings.regions.len().saturating_sub(1));
        let Some(reg) = self.settings.regions.get(n).cloned() else { return };
        let rect = rect_of(reg.rect);
        if !platform::screens().iter().any(|s| s.rect.intersects(rect)) {
            self.say(format!("„{}“ liegt auf keinem angeschlossenen Bildschirm. Bitte neu festlegen.", reg.name));
            return platform::show_main(TITLE);
        }
        match platform::grab(rect) {
            Ok(img) => {
                let scale = img.width() as f32 / rect.width();
                self.finish(img, scale, reg.name, self.settings.region_opens_editor);
            }
            Err(e) => self.failed(e),
        }
    }

    /// Files a fresh capture, copies it and shows it if wanted.
    pub fn finish(&mut self, img: RgbaImage, scale: f32, what: String, open: bool) {
        let now = chrono::Local::now();
        let mut id = now.format("%Y%m%d-%H%M%S-%3f").to_string();
        while self.shots.iter().any(|s| s.id == id) {
            id.push('b');
        }
        let shot = Shot {
            id: id.clone(),
            created: now.format("%Y-%m-%d %H:%M:%S").to_string(),
            what,
            size: [img.width(), img.height()],
            scale: scale.max(0.5),
            marks: vec![],
            tags: vec![],
        };
        let img = Arc::new(img);
        let copied = self.settings.copy && self.put_on_clipboard(&img);
        self.store.put(&shot, img.clone());
        self.asked.insert(id.clone());
        self.shots.insert(0, shot.clone());
        self.keep_marks();
        self.doc = Doc::new(id, img, shot.scale, vec![]);
        if self.settings.sound {
            platform::play_sound();
        }
        self.say(if copied { "Aufgenommen und kopiert" } else { "Aufgenommen" });
        if open {
            platform::show_main(TITLE);
        }
    }

    // ---- The open picture ----

    pub fn open(&mut self, id: &str) {
        if self.doc.id == id {
            return;
        }
        self.keep_marks();
        self.typing = false;
        let Some(s) = self.shots.iter().find(|s| s.id == id).cloned() else { return };
        match self.store.picture(id) {
            Ok(img) => self.doc = Doc::new(s.id, img, s.scale, s.marks),
            Err(_) => self.say("Diese Aufnahme lässt sich nicht mehr öffnen."),
        }
    }

    /// Stores the marks beside the picture so they can be changed later.
    pub fn keep_marks(&mut self) {
        self.doc.drop_empty_text();
        self.doc.settle();
        if let Some(s) = self.shots.iter_mut().find(|s| s.id == self.doc.id) {
            if !Arc::ptr_eq(&self.doc.saved, &self.doc.base) {
                // Cropped, cut or undone: the picture itself is different now.
                self.doc.saved = self.doc.base.clone();
                s.marks = self.doc.marks.clone();
                s.size = [self.doc.base.width(), self.doc.base.height()];
                self.store.put(s, self.doc.base.clone());
            } else if s.marks != self.doc.marks {
                s.marks = self.doc.marks.clone();
                self.store.save_shot(s);
            }
        }
    }

    pub fn discard(&mut self, id: &str) {
        let Some(i) = self.shots.iter().position(|s| s.id == id) else { return };
        if let Err(e) = self.store.discard(id) {
            return self.say(format!("Konnte nicht gelöscht werden: {e}"));
        }
        self.shots.remove(i);
        self.thumbs.remove(id);
        if self.doc.id == id {
            let next = self.shots.get(i.min(self.shots.len().saturating_sub(1))).map(|s| s.id.clone());
            self.doc = Self::sample_doc();
            if let Some(n) = next {
                self.open(&n);
            }
        }
        self.say("In den Papierkorb gelegt");
    }

    pub fn finished(&self) -> RgbaImage {
        render::flatten(&self.doc.base, &self.doc.marks)
    }

    fn put_on_clipboard(&mut self, img: &RgbaImage) -> bool {
        if cfg!(test) {
            return true;
        }
        let data = arboard::ImageData {
            width: img.width() as usize,
            height: img.height() as usize,
            bytes: std::borrow::Cow::Borrowed(img.as_raw()),
        };
        arboard::Clipboard::new().and_then(|mut c| c.set_image(data)).is_ok()
    }

    /// Copies the marked part, or the whole picture when nothing is marked.
    pub fn copy(&mut self) {
        let part = self.canvas.part.filter(|_| self.tool == Tool::Cut).and_then(|r| self.doc.copy_part(r));
        let (img, done) = match part {
            Some(i) => (i, "Ausschnitt kopiert. Anderes Bild öffnen und mit ⌘V einfügen."),
            None => (self.finished(), "Bild kopiert"),
        };
        let ok = self.put_on_clipboard(&img);
        self.clip = Some(img);
        self.say(if ok { done } else { "Kopieren hat nicht geklappt" });
    }

    /// Takes the marked part out of the picture and onto the clipboard.
    pub fn cut(&mut self) {
        let part = self.canvas.part.filter(|_| self.tool == Tool::Cut);
        let Some(r) = part else {
            return self.say("Zuerst mit der Schere einen Bereich aufziehen.");
        };
        let Some(img) = self.doc.copy_part(r) else { return };
        // Without a copy nothing is taken out, so the part can't get lost.
        if !self.put_on_clipboard(&img) {
            return self.say("Ausschneiden hat nicht geklappt");
        }
        self.doc.cut_part(r);
        self.clip = Some(img);
        self.canvas.part = None;
        self.say("Ausgeschnitten. Anderes Bild öffnen und mit ⌘V einfügen.");
    }

    /// Lays the picture from the clipboard onto the open one.
    pub fn paste(&mut self) {
        let system = if cfg!(test) { None } else { arboard::Clipboard::new().and_then(|mut c| c.get_image()).ok() };
        let system = system.and_then(|d| RgbaImage::from_raw(d.width as u32, d.height as u32, d.bytes.into_owned()));
        let Some(img) = system.or_else(|| self.clip.clone()) else {
            return self.say("In der Zwischenablage liegt kein Bild.");
        };
        match self.doc.paste(img) {
            Ok(()) => {
                self.tool = Tool::Select;
                self.say("Eingefügt. Ziehen verschiebt, die Ecken ändern die Größe.");
            }
            Err(e) => self.say(format!("Einfügen hat nicht geklappt: {e}")),
        }
    }

    pub fn crop(&mut self) {
        let Some(r) = self.canvas.part.filter(|_| self.tool == Tool::Crop) else { return };
        if self.doc.crop(r) {
            self.tool = Tool::Select;
            self.say("Zugeschnitten. ⌘Z holt die Ränder zurück.");
        } else {
            self.say("Zuerst die Ränder nach innen ziehen.");
        }
    }

    fn file_name(&self) -> String {
        self.name_of(&self.doc.id)
    }

    fn name_of(&self, id: &str) -> String {
        match self.shots.iter().find(|s| s.id == id) {
            Some(s) => format!("Aufnahme {}", s.created.replace(':', ".")),
            None => "Beispiel".into(),
        }
    }

    /// Writes a finished capture, open or not, as PNG for dragging it somewhere.
    /// Returns where it is and a small preview.
    pub fn file_for_drag(&self, id: &str) -> Result<(PathBuf, Vec<u8>), String> {
        let img = if id == self.doc.id {
            self.finished()
        } else {
            let s = self.shots.iter().find(|s| s.id == id).ok_or("Aufnahme fehlt")?;
            render::flatten(&*self.store.picture(id)?, &s.marks)
        };
        let dir = share_dir();
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let path = dir.join(format!("{}.png", self.name_of(id)));
        std::fs::write(&path, encode_png(&img)?).map_err(|e| e.to_string())?;
        let k = (150.0 / img.width() as f32).min(110.0 / img.height() as f32).min(1.0);
        let side = |v: u32| ((v as f32 * k) as u32).max(1);
        let small = image::imageops::thumbnail(&img, side(img.width()), side(img.height()));
        Ok((path, encode_png(&small)?))
    }

    /// Hands the finished picture to the chosen program, as a file that stays.
    fn open_outside(&mut self) {
        let Some(dir) = pictures_dir() else { return self.say("Der Bilder-Ordner fehlt.") };
        let mut path = dir.join(format!("{}.png", self.file_name()));
        let mut n = 2;
        // An earlier copy may have been worked on since, so it is never overwritten.
        while path.exists() {
            path = dir.join(format!("{} {n}.png", self.file_name()));
            n += 1;
        }
        if let Err(e) = std::fs::create_dir_all(&dir).map_err(|e| e.to_string()).and_then(|_| self.write_to(&path)) {
            return self.say(format!("Das hat nicht geklappt: {e}"));
        }
        let name = program_name(&self.settings.program);
        if platform::open_in(&self.settings.program, &path) {
            self.say(format!("In {name} geöffnet. Die Datei liegt im Ordner Bilder › Screenshot."));
        } else {
            let _ = std::fs::remove_file(&path);
            self.say(format!("{name} lässt sich nicht öffnen. Wähle in den Einstellungen ein anderes Programm."));
        }
    }

    fn save(&mut self) {
        let dialog = rfd::FileDialog::new()
            .set_title("Bild speichern")
            .set_file_name(format!("{}.png", self.file_name()))
            .add_filter("PNG-Bild", &["png"])
            .add_filter("JPEG-Bild", &["jpg", "jpeg"]);
        if let Some(path) = dialog.save_file() {
            let r = self.write_to(&path);
            self.say(match r {
                Ok(()) => "Gespeichert".to_owned(),
                Err(e) => format!("Speichern hat nicht geklappt: {e}"),
            });
        }
    }

    pub fn write_to(&self, path: &std::path::Path) -> Result<(), String> {
        let img = self.finished();
        let jpg = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("jpg") || e.eq_ignore_ascii_case("jpeg"));
        let bytes = if jpg {
            // JPEG has no see-through parts: put white behind them.
            let rgb = image::RgbImage::from_fn(img.width(), img.height(), |x, y| {
                let q = img.get_pixel(x, y).0;
                let t = q[3] as u32;
                image::Rgb([0, 1, 2].map(|k| ((q[k] as u32 * t + 255 * (255 - t)) / 255) as u8))
            });
            let mut out = vec![];
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 92).encode_image(&rgb).map_err(|e| e.to_string())?;
            out
        } else {
            encode_png(&img)?
        };
        std::fs::write(path, bytes).map_err(|e| e.to_string())
    }

    fn share(&mut self, anchor: Rect) {
        let dir = share_dir();
        let path = dir.join(format!("{}.png", self.file_name()));
        let r = std::fs::create_dir_all(&dir).map_err(|e| e.to_string()).and_then(|_| self.write_to(&path));
        match r {
            Ok(()) => platform::share(&path, TITLE, anchor),
            Err(e) => self.say(format!("Teilen hat nicht geklappt: {e}")),
        }
    }

    // ---- Tags and what is shown ----

    /// Makes a new tag. Returns what went wrong, if anything.
    pub fn add_tag(&mut self, name: &str) -> Result<(), String> {
        let name: String = name.trim().chars().take(30).collect();
        if name.is_empty() {
            return Ok(());
        }
        if self.settings.tags.len() >= MAX_TAGS {
            return Err(format!("Höchstens {MAX_TAGS} Tags. Lösche erst eins."));
        }
        if self.settings.tags.iter().any(|t| t.to_lowercase() == name.to_lowercase()) {
            return Err(format!("„{name}“ gibt es schon."));
        }
        self.settings.tags.push(name);
        self.settings_dirty = true;
        Ok(())
    }

    /// Takes a tag off the list. Pictures keep it, but it can't be searched for any more.
    pub fn remove_tag(&mut self, name: &str) {
        self.settings.tags.retain(|t| t != name);
        if self.settings.chosen_tag.as_deref() == Some(name) {
            self.settings.chosen_tag = None;
        }
        self.settings_dirty = true;
    }

    pub fn give_tag(&mut self, id: &str, tag: &str) {
        if id == SAMPLE_ID {
            return self.say("Das Übungsbild lässt sich nicht taggen. Nimm erst etwas auf.");
        }
        let Some(s) = self.shots.iter_mut().find(|s| s.id == id) else { return };
        if s.tags.iter().any(|t| t == tag) {
            return self.say(format!("Das Bild hat „{tag}“ schon."));
        }
        s.tags.push(tag.to_owned());
        let s = s.clone();
        self.store.save_shot(&s);
        self.say(format!("„{tag}“ vergeben"));
    }

    pub fn take_tag(&mut self, id: &str, tag: &str) {
        let Some(s) = self.shots.iter_mut().find(|s| s.id == id) else { return };
        s.tags.retain(|t| t != tag);
        let s = s.clone();
        self.store.save_shot(&s);
    }

    fn tags_of(&self, id: &str) -> Vec<String> {
        self.shots.iter().find(|s| s.id == id).map(|s| s.tags.clone()).unwrap_or_default()
    }

    /// The captures shown at the bottom (and in the middle with previews), as places in `shots`.
    pub fn shown(&self) -> Vec<usize> {
        crate::store::shown(&self.shots, &self.settings, chrono::Local::now().naive_local())
    }

    pub fn set_view(&mut self, mode: ViewMode) {
        self.settings.view_mode = mode;
        if mode != ViewMode::All && self.settings.chosen_tag.as_ref().is_none_or(|t| !self.settings.tags.contains(t)) {
            self.settings.chosen_tag = self.settings.tags.first().cloned();
        }
        self.settings_dirty = true;
    }

    fn reveal(&mut self, id: &str) {
        self.keep_marks();
        match self.store.file_of(id) {
            Some(p) if platform::reveal(&p) => {}
            Some(_) => self.say("Der Ordner lässt sich nicht öffnen."),
            None => self.say("Für dieses Bild gibt es keine Datei."),
        }
    }

    /// A tag let go over `rect` in this frame, if any.
    fn dropped_tag(ctx: &egui::Context, rect: Rect) -> Option<String> {
        let over = ctx.input(|i| i.pointer.primary_released() && i.pointer.latest_pos().is_some_and(|p| rect.contains(p)));
        if over {
            egui::DragAndDrop::take_payload::<TagDrag>(ctx).map(|t| t.0.clone())
        } else {
            None
        }
    }

    /// A tag is being carried over `rect`.
    fn tag_over(ctx: &egui::Context, rect: Rect) -> bool {
        egui::DragAndDrop::has_payload_of_type::<TagDrag>(ctx) && ctx.pointer_latest_pos().is_some_and(|p| rect.contains(p))
    }

    fn tags(&mut self, ui: &mut Ui) {
        let full = self.settings.tags.len() >= MAX_TAGS;
        ui.horizontal(|ui| {
            title(ui, "Tags");
            note(ui, &format!("{} von {MAX_TAGS}", self.settings.tags.len()));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let r = icon_button(ui, Icon::Plus, "Neues Tag", "", Kind::Plain, !full && self.new_tag.is_none());
                if r.clicked() {
                    self.new_tag = Some(String::new());
                }
            });
        });
        if let Some(text) = &mut self.new_tag {
            // Read before the field, which takes Esc for itself.
            let (enter, esc) = ui.input(|s| (s.key_pressed(Key::Enter), s.key_pressed(Key::Escape)));
            let r = ui.add(egui::TextEdit::singleline(text).hint_text("Name des Tags").desired_width(f32::INFINITY));
            let r = named(r, "Name des neuen Tags");
            // Not `clicked_elsewhere`: the click on "+" that opened the field counts as one and
            // closed it again at once. Losing the focus comes only from a later click.
            let left = r.lost_focus();
            if !r.has_focus() && !left {
                r.request_focus();
            }
            if esc {
                self.new_tag = None;
            } else if enter || left {
                let name = self.new_tag.take().unwrap_or_default();
                if let Err(e) = self.add_tag(&name) {
                    self.say(e);
                }
            }
        }
        if self.settings.tags.is_empty() {
            note(ui, "Mit + ein Tag anlegen und dann auf das Bild ziehen.");
            return;
        }
        let on_pic = self.tags_of(&self.doc.id);
        let chosen = (self.settings.view_mode != ViewMode::All).then(|| self.settings.chosen_tag.clone()).flatten();
        let (mut choose, mut delete, mut give, mut take) = (None, None, None, None);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
            for tag in &self.settings.tags {
                let has = on_pic.contains(tag);
                let on = chosen.as_ref() == Some(tag);
                let ink = if on { look::ON_ACCENT } else { look::TEXT };
                let g = ui.painter().layout_no_wrap(tag.clone(), FontId::proportional(12.5), ink);
                let dot = if has { 12.0 } else { 0.0 };
                let (rect, resp) = ui.allocate_exact_size(vec2(g.size().x + 20.0 + dot, 26.0), Sense::click_and_drag());
                let resp = named(resp, tag);
                let fill = match (on, resp.hovered()) {
                    (true, _) => look::ACCENT,
                    (false, true) => look::HOVER,
                    _ => look::RAISED,
                };
                ui.painter().rect_filled(rect, 13, fill);
                if has {
                    ui.painter().circle_filled(pos2(rect.min.x + 13.0, rect.center().y), 3.0, if on { look::ON_ACCENT } else { look::ACCENT });
                }
                ui.painter().galley(pos2(rect.min.x + 10.0 + dot, rect.center().y - g.size().y * 0.5), g, ink);
                if resp.drag_started_by(egui::PointerButton::Primary) {
                    egui::DragAndDrop::set_payload(ui.ctx(), TagDrag(tag.clone()));
                }
                let resp = resp.on_hover_text("Anklicken zeigt die Bilder mit diesem Tag. Auf ein Bild ziehen vergibt es.");
                if resp.clicked() {
                    choose = Some(tag.clone());
                }
                resp.context_menu(|ui| {
                    if has {
                        if ui.button("Von diesem Bild entfernen").clicked() {
                            take = Some(tag.clone());
                            ui.close();
                        }
                    } else if ui.button("Diesem Bild geben").clicked() {
                        give = Some(tag.clone());
                        ui.close();
                    }
                    if ui.button("Tag löschen").clicked() {
                        delete = Some(tag.clone());
                        ui.close();
                    }
                });
            }
        });
        // Tags of the open picture that are no longer on the list.
        let old: Vec<&str> = on_pic.iter().filter(|t| !self.settings.tags.contains(t)).map(|t| t.as_str()).collect();
        if !old.is_empty() {
            note(ui, &format!("Alte Tags auf diesem Bild, nicht mehr suchbar: {}", old.join(", ")));
        }
        let id = self.doc.id.clone();
        if let Some(t) = choose {
            self.settings.chosen_tag = Some(t);
            if self.settings.view_mode == ViewMode::All {
                self.settings.view_mode = ViewMode::Tags;
            }
            self.settings_dirty = true;
        }
        if let Some(t) = give {
            self.give_tag(&id, &t);
        }
        if let Some(t) = take {
            self.take_tag(&id, &t);
        }
        if let Some(t) = delete {
            self.remove_tag(&t);
        }
    }

    fn view(&mut self, ui: &mut Ui) {
        title(ui, "Anzeige");
        let mut mode = self.settings.view_mode;
        if segments(ui, &mut mode, &[(ViewMode::All, "Alles"), (ViewMode::Tags, "Tags"), (ViewMode::Thumbnails, "Thumbnails")]) {
            self.set_view(mode);
        }
        let p = &mut self.settings.period;
        if segments(ui, p, &[(Period::Day, "Tag"), (Period::Week, "Woche"), (Period::Month, "Monat"), (Period::All, "Alles")]) {
            self.settings_dirty = true;
        }
        let n = self.shown().len();
        let text = match (self.settings.view_mode, &self.settings.chosen_tag) {
            (ViewMode::All, _) => format!("{n} von {} Aufnahmen unten in der Leiste.", self.shots.len()),
            (_, Some(t)) if self.settings.tags.contains(t) => format!("{n} mit „{t}“ unten in der Leiste."),
            _ => "Oben ein Tag anklicken.".to_owned(),
        };
        note(ui, &text);
    }

    /// The first 16 shown captures as previews, in place of the open picture.
    fn grid(&mut self, ui: &mut Ui, area: Rect) {
        let all = self.shown();
        let list: Vec<usize> = all.iter().copied().take(16).collect();
        let ctx = ui.ctx().clone();
        if list.is_empty() {
            let text = match &self.settings.chosen_tag {
                Some(t) if self.settings.tags.contains(t) => format!("Keine Bilder mit „{t}“ in diesem Zeitraum."),
                _ => "Rechts ein Tag anklicken, dann erscheinen hier seine Bilder.".to_owned(),
            };
            ui.painter().text(area.center(), Align2::CENTER_CENTER, text, FontId::proportional(14.0), look::MUTED);
            return;
        }
        let inner = area.shrink(20.0);
        let cell = vec2(inner.width() / 4.0, (inner.height() - 40.0) / 4.0);
        let (mut open, mut reveal, mut tagged) = (None, None, None);
        for (k, &i) in list.iter().enumerate() {
            let s = &self.shots[i];
            let id = s.id.clone();
            let label = format!("{}  {}", s.created.get(5..16).unwrap_or(""), s.what);
            let r = Rect::from_min_size(inner.min + vec2(cell.x * (k % 4) as f32, cell.y * (k / 4) as f32), cell).shrink(6.0);
            let resp = ui.interact(r, ui.scope_id().with(("kachel", &id)), Sense::click_and_drag());
            let resp = named(resp, &format!("Vorschau {}", s.created));
            let pic = Rect::from_min_max(r.min, pos2(r.max.x, r.max.y - 20.0));
            self.draw_thumb(ui, pic, i, resp.hovered());
            let at = pos2(r.min.x + 2.0, r.max.y - 8.0);
            ui.painter().with_clip_rect(r).text(at, Align2::LEFT_CENTER, label, FontId::proportional(11.5), look::MUTED);
            if resp.drag_started_by(egui::PointerButton::Primary) {
                self.drag_out = Some(id.clone());
            }
            if let Some(t) = Self::dropped_tag(&ctx, r) {
                tagged = Some((id.clone(), t));
            }
            resp.context_menu(|ui| {
                if ui.button(platform::REVEAL).clicked() {
                    reveal = Some(id.clone());
                    ui.close();
                }
            });
            if resp.clicked() {
                open = Some(id);
            }
        }
        let more = all.len().saturating_sub(16);
        let foot = if more > 0 {
            format!("Die ersten 16; {more} weitere unten in der Leiste. Anklicken öffnet das Bild.")
        } else {
            "Anklicken öffnet das Bild.".to_owned()
        };
        ui.painter().text(pos2(inner.center().x, inner.max.y - 14.0), Align2::CENTER_CENTER, foot, FontId::proportional(12.0), look::MUTED);
        if let Some((id, t)) = tagged {
            self.give_tag(&id, &t);
        }
        if let Some(id) = reveal {
            self.reveal(&id);
        }
        if let Some(id) = open {
            self.open(&id);
            self.settings.view_mode = ViewMode::Tags;
            self.settings_dirty = true;
        }
    }

    /// A capture's preview, fitted into `pic`, with a frame when it is open, pointed at or a tag is
    /// carried over it.
    fn draw_thumb(&mut self, ui: &Ui, pic: Rect, i: usize, over: bool) {
        let s = &self.shots[i];
        let p = ui.painter();
        p.rect_filled(pic, 6, look::BG);
        if let Some(t) = self.thumbs.get(&s.id) {
            let size = t.resolution_vec2();
            let k = ((pic.width() - 8.0) / size.x).min((pic.height() - 8.0) / size.y).min(1.0);
            let uv = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
            p.image(t.id(), Rect::from_center_size(pic.center(), size * k), uv, Color32::WHITE);
        } else if self.asked.insert(s.id.clone()) {
            self.store.want_thumb(&s.id);
        }
        let on = s.id == self.doc.id;
        if Self::tag_over(ui.ctx(), pic.expand2(vec2(0.0, 10.0))) {
            p.rect_stroke(pic, 6, Stroke::new(2.5, look::ACCENT), StrokeKind::Inside);
        } else if on || over {
            let st = if on { Stroke::new(2.0, look::ACCENT) } else { Stroke::new(1.0, look::MUTED) };
            p.rect_stroke(pic, 6, st, StrokeKind::Inside);
        }
    }

    // ---- The window ----

    fn keyboard(&mut self, ctx: &egui::Context) {
        // egui lets go of the field's focus on Esc before anything else sees the key, so the
        // field for a new tag is closed here; otherwise its name would be kept.
        if self.new_tag.is_some() && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            self.new_tag = None;
            return;
        }
        if ctx.egui_wants_keyboard_input() || self.show_settings || self.picker.is_some() {
            return;
        }
        let cmd = Modifiers::COMMAND;
        let hit = |m: Modifiers, k: Key| ctx.input_mut(|i| i.consume_key(m, k));
        if hit(cmd | Modifiers::SHIFT, Key::Z) {
            self.doc.redo();
        }
        if hit(cmd, Key::Z) {
            self.doc.undo();
        }
        if hit(cmd, Key::S) {
            self.save();
        }
        let (copy, cut, paste) = ctx.input(|i| {
            let has = |f: fn(&egui::Event) -> bool| i.events.iter().any(f);
            (
                has(|e| matches!(e, egui::Event::Copy)),
                has(|e| matches!(e, egui::Event::Cut)),
                has(|e| matches!(e, egui::Event::Paste(_) | egui::Event::PasteImage(_))),
            )
        });
        if copy {
            self.copy();
        }
        if cut {
            self.cut();
        }
        if paste {
            self.paste();
        }
        if hit(Modifiers::NONE, Key::Enter) {
            self.crop();
        }
        if hit(cmd, Key::Num0) {
            self.canvas.fit();
        }
        if hit(cmd, Key::Plus) || hit(cmd, Key::Equals) {
            self.canvas.zoom_by(1.25);
        }
        if hit(cmd, Key::Minus) {
            self.canvas.zoom_by(0.8);
        }
        if hit(Modifiers::NONE, Key::Delete) || hit(Modifiers::NONE, Key::Backspace) {
            self.doc.delete_selected();
        }
        if hit(Modifiers::NONE, Key::Escape) {
            self.doc.selected = None;
            self.canvas.part = None;
        }
        for (t, _, _, k) in TOOLS {
            if Key::from_name(k).is_some_and(|k| hit(Modifiers::NONE, k)) {
                self.choose(t);
            }
        }
    }

    fn choose(&mut self, t: Tool) {
        self.tool = t;
        self.doc.selected = None;
    }

    fn top_bar(&mut self, ui: &mut Ui) {
        let mut action = None;
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let icons = [Icon::Area, Icon::Window, Icon::Screen, Icon::Region];
            let tips = [
                "Einen Ausschnitt ziehen oder ein Fenster anklicken",
                "Ein ganzes Fenster aufnehmen, auch wenn es verdeckt ist",
                "Den Bildschirm aufnehmen, auf dem der Mauszeiger steht",
                "Denselben Bereich noch einmal aufnehmen",
            ];
            for (i, (a, name)) in CAPTURES.iter().enumerate() {
                let key = hotkeys::pretty(&self.settings.hotkeys[i]);
                let kind = if i == 0 { Kind::Primary } else { Kind::Plain };
                if named(button(ui, icons[i], name, &key, kind, true), name).on_hover_text(tips[i]).clicked() {
                    action = Some(*a);
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                if icon_button(ui, Icon::Gear, "Einstellungen", "", Kind::Plain, true).clicked() {
                    self.show_settings = true;
                }
                if platform::CAN_SHARE {
                    let r = named(button(ui, Icon::Share, "Teilen", "", Kind::Plain, true), "Teilen");
                    let r = r.on_hover_text("Per Mail, AirDrop, Nachrichten und mehr");
                    if r.clicked() {
                        self.share(r.rect);
                    }
                }
                let tip = format!("Das fertige Bild in {} öffnen", program_name(&self.settings.program));
                if named(button(ui, Icon::Pencil, "Bearbeiten", "", Kind::Plain, true), "Bearbeiten").on_hover_text(tip).clicked() {
                    self.open_outside();
                }
                if named(button(ui, Icon::Save, "Speichern", "", Kind::Plain, true), "Speichern").on_hover_text("⌘S").clicked() {
                    self.save();
                }
                if named(button(ui, Icon::Copy, "Kopieren", "", Kind::Plain, true), "Kopieren").on_hover_text("⌘C").clicked() {
                    self.copy();
                }
            });
        });
        if let Some(a) = action {
            self.act(&ui.ctx().clone(), a);
        }
    }

    fn tool_bar(&mut self, ui: &mut Ui) {
        ui.vertical_centered(|ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            for (t, ic, name, key) in TOOLS {
                let kind = if self.tool == t { Kind::On } else { Kind::Plain };
                if icon_button(ui, ic, name, key, kind, true).clicked() {
                    self.choose(t);
                }
            }
            ui.add_space(10.0);
            if icon_button(ui, Icon::Undo, "Rückgängig", "⌘Z", Kind::Plain, self.doc.can_undo()).clicked() {
                self.doc.undo();
            }
            if icon_button(ui, Icon::Redo, "Wiederholen", "⇧⌘Z", Kind::Plain, self.doc.can_redo()).clicked() {
                self.doc.redo();
            }
            if icon_button(ui, Icon::Trash, "Markierung löschen", "⌫", Kind::Plain, self.doc.selected.is_some()).clicked() {
                self.doc.delete_selected();
            }
        });
    }

    /// What can be done with the part marked by the scissors or the crop frame.
    fn part_panel(&mut self, ui: &mut Ui) {
        let part = self.canvas.part;
        let dims = part.map(|r| format!("{} × {} Pixel", r.width().round(), r.height().round()));
        if self.tool == Tool::Crop {
            title(ui, "Zuschneiden");
            note(ui, "Die Ränder nach innen ziehen. Was dunkel ist, fällt weg.");
            if let Some(d) = dims {
                ui.label(d);
            }
            ui.horizontal(|ui| {
                if named(button(ui, Icon::Crop, "Zuschneiden", "Enter", Kind::Primary, true), "Ränder abschneiden").clicked() {
                    self.crop();
                }
            });
            if ui.button("Abbrechen").clicked() {
                self.choose(Tool::Select);
            }
            return;
        }
        title(ui, "Ausschneiden");
        match dims {
            Some(d) => {
                ui.label(d);
                if named(button(ui, Icon::Cut, "Ausschneiden", "⌘X", Kind::On, true), "Teil ausschneiden").clicked() {
                    self.cut();
                }
                if named(button(ui, Icon::Copy, "Kopieren", "⌘C", Kind::On, true), "Teil kopieren").clicked() {
                    self.copy();
                }
                if named(button(ui, Icon::Crop, "Nur das behalten", "", Kind::On, true), "Nur das behalten").clicked() {
                    self.tool = Tool::Crop;
                    self.crop();
                }
            }
            None => note(ui, "Auf dem Bild einen Bereich aufziehen. Danach unten ein anderes Bild öffnen und einfügen."),
        }
        self.paste_button(ui);
    }

    fn paste_button(&mut self, ui: &mut Ui) {
        if named(button(ui, Icon::Paste, "Einfügen", "⌘V", Kind::On, true), "Einfügen").clicked() {
            self.paste();
        }
    }

    /// Looks of the selected mark, or of the next one the tool will draw.
    fn properties(&mut self, ui: &mut Ui) {
        self.typing = false;
        let on_text = self.doc.selected.and_then(|i| self.doc.marks.get(i)).is_some_and(|m| matches!(m, Mark::Text { .. }));
        self.canvas.type_now &= on_text;
        if matches!(self.tool, Tool::Cut | Tool::Crop) {
            return self.part_panel(ui);
        }
        let k = self.doc.scale;
        let next = self.doc.next_number;
        let look = &mut self.settings.look;
        let sel = self.doc.selected.and_then(|i| self.doc.marks.get_mut(i));
        let chosen = sel.is_some();
        let kind = match (&sel, self.tool) {
            (Some(Mark::Arrow { .. }), _) | (None, Tool::Arrow) => Tool::Arrow,
            (Some(Mark::Blur { .. }), _) | (None, Tool::Blur) => Tool::Blur,
            (Some(Mark::Number { .. }), _) | (None, Tool::Number) => Tool::Number,
            (Some(Mark::Text { .. }), _) | (None, Tool::Text) => Tool::Text,
            (Some(Mark::Picture { .. }), _) | (None, _) => Tool::Select,
        };
        let mut dirty = false;
        match kind {
            Tool::Select | Tool::Cut | Tool::Crop => {
                if let Some(Mark::Picture { min, max, piece }) = sel {
                    title(ui, "Eingefügtes Bild");
                    note(ui, "Ziehen verschiebt, die Ecken ändern die Größe.");
                    if ui.button("Originalgröße").clicked() {
                        let (w, h) = piece.img().dimensions();
                        *max = [min[0] + w as f32, min[1] + h as f32];
                    }
                } else {
                    title(ui, "Auswählen");
                    note(ui, "Klicke auf einen Pfeil, eine Zahl, einen Text oder ein eingefügtes Bild, um es zu verschieben oder zu ändern.");
                }
                self.paste_button(ui);
            }
            Tool::Text => {
                title(ui, "Text");
                let mut from_mark = None;
                if let Some(Mark::Text { text, size, color, fill, .. }) = sel {
                    let edit = egui::TextEdit::multiline(text).hint_text("Text eingeben").desired_rows(3).desired_width(f32::INFINITY);
                    let r = ui.add(edit);
                    let r = r.on_hover_text("Enter beginnt eine neue Zeile");
                    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::MultilineTextInput, true, "Text eingeben"));
                    if std::mem::take(&mut self.canvas.type_now) {
                        r.request_focus();
                        self.typing = true;
                    }
                    self.typing |= r.has_focus();
                    look.text_color = *color;
                    look.text_size = *size / k;
                    look.text_fill = *fill;
                    from_mark = Some((size, color, fill));
                }
                dirty |= swatches(ui, &mut look.text_color);
                dirty |= slider(ui, "Größe", &mut look.text_size, 10.0..=72.0);
                note(ui, "Hintergrund");
                let fills = [(TextFill::White, "Weiß"), (TextFill::Color, "Farbe"), (TextFill::None, "Keiner")];
                dirty |= segments(ui, &mut look.text_fill, &fills);
                if let (Some((s, c, f)), true) = (from_mark, dirty) {
                    (*s, *c, *f) = (look.text_size * k, look.text_color, look.text_fill);
                }
                if !chosen {
                    note(ui, "Auf das Bild klicken und schreiben.");
                }
            }
            Tool::Arrow => {
                title(ui, "Pfeil");
                let mut from_mark = None;
                if let Some(Mark::Arrow { width, color, style, .. }) = sel {
                    look.arrow_color = *color;
                    look.arrow_width = *width / k;
                    look.arrow_style = *style;
                    from_mark = Some((width, color, style));
                }
                dirty |= swatches(ui, &mut look.arrow_color);
                dirty |= slider(ui, "Stärke", &mut look.arrow_width, 2.0..=24.0);
                let styles = [(ArrowStyle::Tapered, "Keil"), (ArrowStyle::Straight, "Gerade"), (ArrowStyle::Double, "Doppelt")];
                dirty |= segments(ui, &mut look.arrow_style, &styles);
                if let (Some((w, c, s)), true) = (from_mark, dirty) {
                    (*w, *c, *s) = (look.arrow_width * k, look.arrow_color, look.arrow_style);
                }
                if !chosen {
                    note(ui, "Auf dem Bild ziehen. Mit ⇧ in 45°-Schritten.");
                }
            }
            Tool::Blur => {
                title(ui, "Unschärfe");
                let mut from_mark = None;
                if let Some(Mark::Blur { strength, style, .. }) = sel {
                    look.blur_strength = *strength / k;
                    look.blur_style = *style;
                    from_mark = Some((strength, style));
                }
                dirty |= segments(ui, &mut look.blur_style, &[(BlurStyle::Soft, "Weich"), (BlurStyle::Pixels, "Pixel")]);
                dirty |= slider(ui, "Stärke", &mut look.blur_strength, 4.0..=40.0);
                if let (Some((s, t)), true) = (from_mark, dirty) {
                    (*s, *t) = (look.blur_strength * k, look.blur_style);
                }
                note(ui, "Für Passwörter und Kontodaten eine hohe Stärke wählen.");
            }
            Tool::Number => {
                title(ui, "Zahl");
                let mut value = next;
                let mut from_mark = None;
                if let Some(Mark::Number { value: v, size, color, .. }) = sel {
                    look.number_color = *color;
                    look.number_size = *size / k;
                    value = *v;
                    from_mark = Some((v, size, color));
                }
                dirty |= swatches(ui, &mut look.number_color);
                dirty |= slider(ui, "Größe", &mut look.number_size, 18.0..=90.0);
                let mut new_value = false;
                ui.horizontal(|ui| {
                    let l = ui.label(if chosen { "Zahl" } else { "Nächste Zahl" }).id;
                    new_value = ui.add(DragValue::new(&mut value).range(0..=999).speed(0.1)).labelled_by(l).changed();
                    if !chosen && next != 1 && ui.button("Bei 1 beginnen").clicked() {
                        value = 1;
                        new_value = true;
                    }
                });
                match from_mark {
                    Some((v, s, c)) if dirty || new_value => {
                        (*v, *s, *c) = (value, look.number_size * k, look.number_color);
                        if new_value {
                            self.doc.next_number = value.saturating_add(1);
                        }
                    }
                    None if new_value => self.doc.next_number = value,
                    _ => {}
                }
                if !chosen {
                    note(ui, "Jeder Klick setzt die nächste Zahl.");
                }
            }
        }
        self.settings_dirty |= dirty;
    }

    fn regions(&mut self, ui: &mut Ui) {
        let (mut define, mut capture, mut remove) = (None, None, None);
        ui.horizontal(|ui| {
            title(ui, "Fester Bereich");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if !self.settings.regions.is_empty()
                    && icon_button(ui, Icon::Plus, "Weiteren Bereich festlegen", "", Kind::Plain, true).clicked()
                {
                    define = Some(None);
                }
            });
        });
        let key = hotkeys::pretty(&self.settings.hotkeys[3]);
        if self.settings.regions.is_empty() {
            note(ui, "Einmal festlegen, dann beliebig oft genau diesen Ausschnitt aufnehmen.");
            let r = button(ui, Icon::Region, "Bereich festlegen", "", Kind::On, true);
            if named(r, "Bereich festlegen").clicked() {
                define = Some(None);
            }
        }
        for i in 0..self.settings.regions.len() {
            let on = i == self.settings.active_region;
            let f = Frame::new().fill(if on { look::RAISED } else { look::PANEL }).corner_radius(8).inner_margin(Margin::same(8));
            let inner = f.show(ui, |ui| {
                ui.set_width(ui.available_width());
                if self.renaming == Some(i) {
                    let r = ui.add(egui::TextEdit::singleline(&mut self.settings.regions[i].name).desired_width(f32::INFINITY));
                    r.request_focus();
                    if r.clicked_elsewhere() || ui.input(|s| s.key_pressed(Key::Enter) || s.key_pressed(Key::Escape)) {
                        if self.settings.regions[i].name.trim().is_empty() {
                            self.settings.regions[i].name = format!("Bereich {}", i + 1);
                        }
                        self.renaming = None;
                        self.settings_dirty = true;
                    }
                } else {
                    let reg = &self.settings.regions[i];
                    ui.horizontal(|ui| {
                        ui.add(egui::Label::new(RichText::new(&reg.name).color(if on { look::ACCENT } else { look::TEXT })).truncate());
                        note(ui, &format!("{} × {}", reg.rect[2].round(), reg.rect[3].round()));
                    });
                }
                if on {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 5.0;
                        ui.spacing_mut().button_padding.x = 7.0;
                        if ui.button("Neu festlegen").clicked() {
                            define = Some(Some(i));
                        }
                        if ui.button("Name").clicked() {
                            self.renaming = Some(i);
                        }
                        if ui.button("Entfernen").clicked() {
                            remove = Some(i);
                        }
                    });
                }
            });
            if !on {
                let r = ui.interact(inner.response.rect, ui.scope_id().with(("bereich", i)), Sense::click());
                if named(r, &format!("{} wählen", self.settings.regions[i].name)).clicked() {
                    self.settings.active_region = i;
                    self.settings_dirty = true;
                }
            }
        }
        if !self.settings.regions.is_empty() {
            let r = button(ui, Icon::Region, "Jetzt aufnehmen", &key, Kind::On, true);
            if named(r, "Jetzt aufnehmen").clicked() {
                capture = Some(());
            }
            note(ui, "Das Bild landet in der Zwischenablage und unten in der Leiste.");
        }
        if let Some(i) = remove {
            self.settings.regions.remove(i);
            let last = self.settings.regions.len().saturating_sub(1);
            self.settings.active_region = self.settings.active_region.min(last);
            self.renaming = None;
            self.settings_dirty = true;
        }
        let ctx = ui.ctx().clone();
        if let Some(replace) = define {
            self.no_access = !platform::has_access();
            if !self.no_access {
                self.pick(&ctx, Mode::Define { replace, then_capture: false });
            }
        }
        if capture.is_some() {
            self.act(&ctx, Action::Region);
        }
    }

    fn strip(&mut self, ui: &mut Ui) {
        if self.shots.is_empty() {
            ui.centered_and_justified(|ui| note(ui, "Hier sammeln sich deine Aufnahmen. Oben siehst du ein Übungsbild."));
            return;
        }
        let list = self.shown();
        if list.is_empty() {
            let text = match (self.settings.view_mode, &self.settings.chosen_tag) {
                (ViewMode::All, _) => "Keine Aufnahmen in diesem Zeitraum. Rechts unter „Anzeige“ einen längeren wählen.".to_owned(),
                (_, Some(t)) if self.settings.tags.contains(t) => format!("Keine Bilder mit „{t}“ in diesem Zeitraum."),
                _ => "Rechts ein Tag anklicken, dann erscheinen hier seine Bilder.".to_owned(),
            };
            ui.centered_and_justified(|ui| note(ui, &text));
            return;
        }
        let ctx = ui.ctx().clone();
        let (mut open, mut discard, mut reveal, mut tagged) = (None, None, None, None);
        egui::ScrollArea::horizontal().auto_shrink(false).show_viewport(ui, |ui, view| {
            const W: f32 = 128.0;
            let step = W + 10.0;
            let h = ui.available_height().min(96.0);
            let (all, _) = ui.allocate_exact_size(vec2(step * list.len() as f32, h), Sense::hover());
            // Only the previews in view are drawn and loaded.
            let first = (view.min.x / step).floor().max(0.0) as usize;
            let last = ((view.max.x / step).ceil() as usize).min(list.len());
            for (k, &i) in list.iter().enumerate().take(last).skip(first) {
                let r = Rect::from_min_size(all.min + vec2(step * k as f32, 0.0), vec2(W, h));
                let id = self.shots[i].id.clone();
                let resp = ui.interact(r, ui.scope_id().with(&id), Sense::click_and_drag());
                let resp = named(resp, &format!("Aufnahme {}", self.shots[i].created));
                if resp.drag_started_by(egui::PointerButton::Primary) {
                    self.drag_out = Some(id.clone());
                }
                if let Some(t) = Self::dropped_tag(&ctx, r) {
                    tagged = Some((id.clone(), t));
                }
                resp.context_menu(|ui| {
                    if ui.button(platform::REVEAL).clicked() {
                        reveal = Some(id.clone());
                        ui.close();
                    }
                });
                let pic = Rect::from_min_size(r.min, vec2(W, h - 20.0));
                let over = ui.rect_contains_pointer(r);
                self.draw_thumb(ui, pic, i, over);
                let s = &self.shots[i];
                let on = s.id == self.doc.id;
                let p = ui.painter();
                let time = s.created.get(11..16).unwrap_or("");
                let mut what: String = s.what.chars().take(13).collect();
                if s.what.chars().count() > 13 {
                    what.push('…');
                }
                let at = pos2(r.min.x + 2.0, r.max.y - 8.0);
                p.text(at, Align2::LEFT_CENTER, format!("{time}  {what}"), FontId::proportional(11.5), if on { look::TEXT } else { look::MUTED });
                if over {
                    let b = Rect::from_min_size(pic.right_top() + vec2(-30.0, 4.0), Vec2::splat(26.0));
                    let br = named(ui.interact(b, ui.scope_id().with((&s.id, "weg")), Sense::click()), "In den Papierkorb");
                    ui.painter().rect_filled(b, 6, if br.hovered() { look::HOVER } else { look::PANEL });
                    look::icon(ui.painter(), Icon::Trash, b.center(), if br.hovered() { look::BAD } else { look::TEXT });
                    if br.on_hover_text("In den Papierkorb").clicked() {
                        discard = Some(s.id.clone());
                        continue;
                    }
                }
                if resp.clicked() {
                    open = Some(s.id.clone());
                }
            }
        });
        if let Some((id, t)) = tagged {
            self.give_tag(&id, &t);
        }
        if let Some(id) = reveal {
            self.reveal(&id);
        }
        if let Some(id) = discard {
            self.discard(&id);
        } else if let Some(id) = open {
            self.open(&id);
            if self.settings.view_mode == ViewMode::Thumbnails {
                self.settings.view_mode = ViewMode::Tags;
                self.settings_dirty = true;
            }
        }
    }

    fn settings_window(&mut self, ctx: &egui::Context) {
        if !self.show_settings {
            return;
        }
        let was_recording = self.recording.is_some();
        // While recording, the next suitable key press becomes the shortcut.
        if let Some(i) = self.recording {
            let press = ctx.input(|s| {
                s.events.iter().find_map(|e| match e {
                    egui::Event::Key { key, physical_key, pressed: true, modifiers, .. } => {
                        Some((physical_key.unwrap_or(*key), *modifiers))
                    }
                    _ => None,
                })
            });
            if let Some((key, m)) = press {
                if key == Key::Escape {
                    self.set_hotkey(i, None);
                } else if let Some(k) = hotkeys::from_press(key, m) {
                    self.set_hotkey(i, Some(k));
                }
            }
        }
        let mut close = false;
        let before = serde_json::to_string(&self.settings).ok();
        let r = egui::Modal::new(egui::Id::unique("einstellungen"))
            .frame(Frame::window(&ctx.global_style()).inner_margin(Margin::same(22)).corner_radius(12))
            .show(ctx, |ui| {
            ui.set_width(430.0);
            ui.heading("Einstellungen");
            ui.add_space(6.0);
            // In a small window the list scrolls, so "Fertig" always stays in reach.
            let room = ctx.content_rect().height() - 150.0;
            egui::ScrollArea::vertical().min_scrolled_height(room).max_height(room).show(ui, |ui| {
            ui.set_width(430.0);
            title(ui, "Tastenkürzel");
            note(ui, "Gelten überall, auch wenn Screenshot im Hintergrund läuft. Zum Ändern anklicken und die neue Kombination drücken.");
            for (i, (_, name)) in CAPTURES.iter().enumerate() {
                ui.horizontal(|ui| {
                    left_label(ui, 120.0, name);
                    let rec = self.recording == Some(i);
                    let key = &self.settings.hotkeys[i];
                    let text = match (rec, key.is_empty()) {
                        (true, _) => "Tasten drücken …".to_owned(),
                        (_, true) => "keins".to_owned(),
                        _ => hotkeys::pretty(key),
                    };
                    let b = egui::Button::new(RichText::new(text).color(if rec { look::ACCENT } else { look::TEXT }));
                    let b = ui.add_sized([130.0, 26.0], b);
                    if named(b, &format!("Kürzel für {name}")).clicked() {
                        self.recording = Some(i);
                        if let Some(h) = &mut self.hotkeys {
                            h.clear();
                        }
                    }
                    if let Some(e) = self.hotkeys.as_ref().and_then(|h| h.errors[i].clone()) {
                        ui.label(RichText::new(e).size(12.0).color(look::BAD));
                    }
                });
            }
            ui.add_space(8.0);
            title(ui, "Nach der Aufnahme");
            let s = &mut self.settings;
            ui.checkbox(&mut s.copy, "In die Zwischenablage kopieren");
            ui.checkbox(&mut s.open_editor, "Editor öffnen");
            ui.checkbox(&mut s.region_opens_editor, "Editor auch beim festen Bereich öffnen");
            ui.checkbox(&mut s.sound, "Ton abspielen");
            ui.add_space(8.0);
            title(ui, "Programm zum Bearbeiten");
            ui.horizontal(|ui| {
                left_label(ui, 180.0, &program_name(&s.program));
                if ui.button("Anderes wählen …").clicked() {
                    let pick = rfd::FileDialog::new().set_title("Programm wählen").set_directory("/Applications");
                    let pick = if cfg!(target_os = "macos") { pick.add_filter("Programme", &["app"]) } else { pick };
                    if let Some(p) = pick.pick_file() {
                        s.program = p.to_string_lossy().into_owned();
                    }
                }
            });
            note(ui, "„Bearbeiten“ öffnet dort eine Kopie des fertigen Bildes. Sie liegt im Ordner Bilder › Screenshot.");
            ui.add_space(8.0);
            title(ui, "Im Hintergrund");
            ui.checkbox(&mut s.keep_running, "Weiterlaufen, wenn das Fenster geschlossen wird");
            note(ui, "Beenden geht dann über das Symbol in der Menüleiste oder mit ⌘Q.");
            let mut on = self.at_login_on;
            if ui.checkbox(&mut on, "Beim Anmelden starten (Load on Startup)").changed() {
                match crate::autostart::set(on) {
                    Ok(()) => self.at_login_on = crate::autostart::is_on(),
                    Err(e) => self.say(format!("Das hat nicht geklappt: {e}")),
                }
            }
            note(ui, "Screenshot startet dann nach dem Anmelden von selbst und wartet still in der Menüleiste.");
            });
            ui.add_space(8.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| close = ui.button("Fertig").clicked());
        });
        self.settings_dirty |= before !=serde_json::to_string(&self.settings).ok();
        if close || (r.should_close() && !was_recording) {
            if self.recording.is_some() {
                self.set_hotkey(0, None);
            }
            self.show_settings = false;
        }
    }

    /// Ends recording; None keeps the old shortcut.
    fn set_hotkey(&mut self, i: usize, key: Option<String>) {
        self.recording = None;
        if let Some(k) = key {
            self.settings.hotkeys[i] = k;
            self.settings_dirty = true;
        }
        if let Some(h) = &mut self.hotkeys {
            h.apply(&self.settings.hotkeys);
        }
        if let Some(t) = &mut self.tray {
            t.update(&self.settings.hotkeys);
        }
    }

    fn canvas_extras(&mut self, ui: &mut Ui, area: Rect, grid: bool) {
        if !grid {
            self.zoom_and_chip(ui, area);
        }
        self.notices(ui, area);
    }

    fn zoom_and_chip(&mut self, ui: &mut Ui, area: Rect) {
        // Zoom, bottom right.
        let r = Rect::from_min_size(area.right_bottom() - vec2(212.0, 46.0), vec2(200.0, 34.0));
        ui.painter().rect_filled(r, 8, look::PANEL);
        let mut bar = ui.new_child(egui::UiBuilder::new().max_rect(r.shrink2(vec2(4.0, 4.0))).layout(egui::Layout::left_to_right(egui::Align::Center)));
        bar.spacing_mut().item_spacing.x = 4.0;
        let flat = |t: &str| egui::Button::new(t).fill(Color32::TRANSPARENT);
        if named(bar.add(flat("−")), "Kleiner").clicked() {
            self.canvas.zoom_by(0.8);
        }
        let pct = format!("{:.0} %", self.canvas.zoom_level(&self.doc) * 100.0);
        bar.add_sized([52.0, 26.0], egui::Label::new(pct));
        if named(bar.add(flat("+")), "Größer").clicked() {
            self.canvas.zoom_by(1.25);
        }
        if bar.add(flat("Einpassen")).clicked() {
            self.canvas.fit();
        }

        // The finished picture to drag away, bottom left.
        if platform::CAN_SHARE {
            let r = Rect::from_min_size(area.left_bottom() + vec2(12.0, -46.0), vec2(164.0, 34.0));
            let resp = ui.interact(r, ui.scope_id().with("herausziehen"), Sense::click_and_drag());
            let resp = named(resp, "Als PNG herausziehen");
            let over = resp.hovered();
            ui.painter().rect_filled(r, 8, if over { look::HOVER } else { look::PANEL });
            look::icon(ui.painter(), Icon::Grip, pos2(r.min.x + 16.0, r.center().y), look::ACCENT);
            let at = pos2(r.min.x + 30.0, r.center().y);
            ui.painter().text(at, Align2::LEFT_CENTER, "Als PNG herausziehen", FontId::proportional(12.5), look::TEXT);
            let resp = resp.on_hover_cursor(egui::CursorIcon::Grab);
            if resp.drag_started_by(egui::PointerButton::Primary) {
                self.drag_out = Some(self.doc.id.clone());
            } else if resp.clicked() {
                self.say("Von hier in einen Finder-Ordner oder auf den Schreibtisch ziehen.");
            }
        }
    }

    fn notices(&mut self, ui: &mut Ui, area: Rect) {
        if self.no_access {
            let r = Rect::from_center_size(area.center(), vec2(440.0, 190.0));
            ui.painter().rect_filled(r, 12, look::PANEL);
            ui.painter().rect_stroke(r, 12, Stroke::new(1.0, look::ACCENT), StrokeKind::Inside);
            let mut b = ui.new_child(egui::UiBuilder::new().max_rect(r.shrink(22.0)));
            title(&mut b, "Einmal erlauben, dann geht's los");
            b.label("macOS fragt, ob Screenshot den Bildschirm aufnehmen darf. Schalte Screenshot unter „Bildschirmaufnahme“ ein und starte das Programm danach neu.");
            b.add_space(6.0);
            if b.button("Systemeinstellungen öffnen").clicked() {
                platform::request_access();
            }
        }

        if let Some((text, since)) = &self.toast {
            let left = Duration::from_millis(2600).saturating_sub(since.elapsed());
            if left.is_zero() {
                self.toast = None;
            } else {
                let g = ui.painter().layout(text.clone(), FontId::proportional(14.0), look::TEXT, area.width() - 80.0);
                let r = Rect::from_center_size(pos2(area.center().x, area.min.y + 34.0), g.size() + vec2(32.0, 18.0));
                ui.painter().rect_filled(r, 9, look::RAISED);
                ui.painter().rect_stroke(r, 9, Stroke::new(1.0, look::LINE), StrokeKind::Inside);
                ui.painter().galley(r.center() - g.size() * 0.5, g, look::TEXT);
                ui.ctx().request_repaint_after(left);
            }
        }
    }

    pub fn window(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        while let Ok(t) = self.store.thumbs.try_recv() {
            let tex = ctx.load_texture("vorschau", color_image(&t.img), TextureOptions::LINEAR);
            self.thumbs.insert(t.id, tex);
        }
        self.keyboard(&ctx);

        let side = |m: Margin| Frame::new().fill(look::PANEL).inner_margin(m);
        egui::Panel::top("oben").exact_size(54.0).frame(side(Margin::symmetric(12, 0))).show(ui, |ui| self.top_bar(ui));
        egui::Panel::bottom("leiste").exact_size(116.0).frame(side(Margin::symmetric(12, 10))).show(ui, |ui| self.strip(ui));
        egui::Panel::left("werkzeuge").exact_size(54.0).resizable(false).frame(side(Margin::symmetric(0, 12))).show(ui, |ui| self.tool_bar(ui));
        egui::Panel::right("eigenschaften").exact_size(268.0).resizable(false).frame(side(Margin::same(16))).show(ui, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                self.properties(ui);
                ui.add_space(8.0);
                ui.separator();
                ui.add_space(4.0);
                self.regions(ui);
                ui.add_space(8.0);
                ui.separator();
                ui.add_space(4.0);
                self.tags(ui);
                ui.add_space(8.0);
                ui.separator();
                ui.add_space(4.0);
                self.view(ui);
            });
        });
        let grid = self.settings.view_mode == ViewMode::Thumbnails;
        egui::CentralPanel::no_frame().show(ui, |ui| {
            let area = ui.available_rect_before_wrap();
            if grid {
                ui.painter().rect_filled(area, 0, look::BG);
                self.grid(ui, area);
            } else {
                self.canvas.show(ui, &mut self.doc, self.tool, &self.settings.look);
                if Self::tag_over(&ctx, area) {
                    ui.painter().rect_stroke(area.shrink(3.0), 8, Stroke::new(3.0, look::ACCENT), StrokeKind::Inside);
                }
                if let Some(t) = Self::dropped_tag(&ctx, area) {
                    let id = self.doc.id.clone();
                    self.give_tag(&id, &t);
                }
            }
            self.canvas_extras(ui, area, grid);
        });
        // The tag being carried follows the pointer.
        if let (Some(t), Some(at)) = (egui::DragAndDrop::payload::<TagDrag>(&ctx), ctx.pointer_latest_pos()) {
            let p = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("getragenes-tag")));
            let g = p.layout_no_wrap(t.0.clone(), FontId::proportional(12.5), look::ON_ACCENT);
            let r = Rect::from_min_size(at + vec2(10.0, 8.0), g.size() + vec2(20.0, 10.0));
            p.rect_filled(r, 13, look::ACCENT);
            p.galley(r.center() - g.size() * 0.5, g, look::ON_ACCENT);
            ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
        }
        self.settings_window(&ctx);

        let held = ctx.input(|i| i.pointer.any_down());
        if !held && !self.canvas.busy() && !self.typing && !self.canvas.type_now {
            self.keep_marks();
            if std::mem::take(&mut self.settings_dirty) {
                self.store.save_settings(&self.settings);
            }
        }
    }
}

/// A label that starts at the left edge of a column of fixed width.
fn left_label(ui: &mut Ui, width: f32, text: &str) -> egui::Response {
    let size = vec2(width, 26.0);
    ui.allocate_ui_with_layout(size, egui::Layout::left_to_right(egui::Align::Center), |ui| {
        ui.set_min_size(size);
        ui.label(text)
    })
    .inner
}

fn slider(ui: &mut Ui, name: &str, v: &mut f32, range: std::ops::RangeInclusive<f32>) -> bool {
    ui.horizontal(|ui| {
        let l = left_label(ui, 44.0, name).id;
        let s = ui.add(Slider::new(v, range.clone()).show_value(false)).labelled_by(l).changed();
        let d = ui.add(DragValue::new(v).range(range).fixed_decimals(0).speed(0.2)).labelled_by(l).changed();
        s || d
    })
    .inner
}

fn share_dir() -> PathBuf {
    std::env::temp_dir().join("screenshot-teilen")
}

/// Where copies for other programs go.
fn pictures_dir() -> Option<PathBuf> {
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })?;
    Some(PathBuf::from(home).join("Pictures").join("Screenshot"))
}

/// "/Applications/PhotoCraft.app" as people call it.
fn program_name(program: &str) -> String {
    let p = std::path::Path::new(program);
    p.file_stem().map_or_else(|| program.to_owned(), |s| s.to_string_lossy().into_owned())
}

impl eframe::App for App {
    fn raw_input_hook(&mut self, _: &egui::Context, raw: &mut egui::RawInput) {
        // The system keeps the end of a drag to itself, so the window has to be told.
        if let Some(pos) = self.let_go.take() {
            raw.events.push(egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::NONE,
            });
            raw.events.push(egui::Event::PointerGone);
        }
    }

    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        if let Some((since, tx)) = self.tray_soon.take() {
            let left = Duration::from_millis(500).saturating_sub(since.elapsed());
            if left.is_zero() {
                self.tray = Tray::new(tx, ctx.clone(), &self.settings.hotkeys);
                // Only with the symbol there is a way back to the window.
                if std::mem::take(&mut self.start_hidden) && self.tray.is_some() && !self.no_access {
                    platform::hide_app();
                }
            } else {
                self.tray_soon = Some((since, tx));
                ctx.request_repaint_after(left);
            }
        }
        while let Ok(a) = self.rx.try_recv() {
            self.act(ctx, a);
        }
        if ctx.input(|i| i.viewport().close_requested()) && !self.quitting {
            self.keep_marks();
            if self.settings.keep_running && self.tray.is_some() {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                platform::hide_app();
            }
        }
        if self.picker.is_some() {
            // The selection windows belong to the main window, which may be hidden right now.
            ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::RequestPaintWhileHidden);
            ctx.request_repaint_after(Duration::from_millis(16));
        }
    }

    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        self.window(ui);
        let ctx = ui.ctx().clone();
        if let Some(id) = self.drag_out.take() {
            match self.file_for_drag(&id) {
                Ok((path, preview)) => {
                    if platform::drag_file(&path, TITLE, &preview) {
                        self.let_go = ctx.input(|i| i.pointer.latest_pos());
                        ctx.request_repaint();
                    }
                }
                Err(e) => self.say(format!("Das hat nicht geklappt: {e}")),
            }
        }
        if let Some(out) = self.picker.as_mut().and_then(|p| p.show(&ctx)) {
            self.picked(out);
        }
    }

    fn on_exit(&mut self) {
        self.keep_marks();
        self.store.save_settings(&self.settings);
    }
}
