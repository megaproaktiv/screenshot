//! Settings and the collection of captures, all kept on this computer.

use crate::model::{ArrowStyle, BlurStyle, Mark, Rgb, TextFill};
use image::RgbaImage;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Region {
    pub name: String,
    /// x, y, width, height in desktop points.
    pub rect: [f32; 4],
}

/// How new marks look. Sizes are in points and grow with the screen's sharpness.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Look {
    pub arrow_color: Rgb,
    pub arrow_width: f32,
    pub arrow_style: ArrowStyle,
    pub blur_strength: f32,
    pub blur_style: BlurStyle,
    pub number_color: Rgb,
    pub number_size: f32,
    pub text_color: Rgb,
    pub text_size: f32,
    pub text_fill: TextFill,
}

impl Default for Look {
    fn default() -> Self {
        Self {
            arrow_color: [229, 56, 59],
            arrow_width: 6.0,
            arrow_style: ArrowStyle::Tapered,
            blur_strength: 12.0,
            blur_style: BlurStyle::Soft,
            number_color: [229, 56, 59],
            number_size: 34.0,
            text_color: [229, 56, 59],
            text_size: 20.0,
            text_fill: TextFill::White,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Area, window, whole screen, fixed region.
    pub hotkeys: [String; 4],
    pub open_editor: bool,
    pub copy: bool,
    pub sound: bool,
    pub keep_running: bool,
    pub regions: Vec<Region>,
    pub active_region: usize,
    pub region_opens_editor: bool,
    /// The program pictures are handed to for further editing: a name or where it is.
    pub program: String,
    pub look: Look,
    /// At most `MAX_TAGS`, in the order they were made.
    pub tags: Vec<String>,
    pub chosen_tag: Option<String>,
    pub view_mode: ViewMode,
    pub period: Period,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            hotkeys: ["1", "2", "3", "4"].map(|n| format!("control+shift+Digit{n}")),
            open_editor: true,
            copy: true,
            sound: true,
            keep_running: true,
            regions: vec![],
            active_region: 0,
            region_opens_editor: false,
            program: "PhotoCraft".into(),
            look: Look::default(),
            tags: vec![],
            chosen_tag: None,
            view_mode: ViewMode::All,
            period: Period::All,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Shot {
    pub id: String,
    /// Local time as "2026-12-16 16:48:05".
    pub created: String,
    pub what: String,
    pub size: [u32; 2],
    pub scale: f32,
    pub marks: Vec<Mark>,
    /// May still hold tags that were deleted from the list since; those are no longer searchable.
    #[serde(default)]
    pub tags: Vec<String>,
}

impl Shot {
    /// When it was taken, read from `created`.
    pub fn when(&self) -> Option<chrono::NaiveDateTime> {
        let c = &self.created;
        let n = |r: std::ops::Range<usize>| c.get(r)?.parse::<u32>().ok();
        chrono::NaiveDate::from_ymd_opt(n(0..4)? as i32, n(5..7)?, n(8..10)?)?.and_hms_opt(n(11..13)?, n(14..16)?, n(17..19)?)
    }
}

pub const MAX_TAGS: usize = 15;

/// What the strip at the bottom shows.
#[derive(Clone, Copy, PartialEq, Debug, Default, Serialize, Deserialize)]
pub enum ViewMode {
    #[default]
    All,
    /// Only the pictures with the chosen tag.
    Tags,
    /// As `Tags`, and the first 16 of them as previews in the middle.
    Thumbnails,
}

/// How old the pictures shown may be.
#[derive(Clone, Copy, PartialEq, Debug, Default, Serialize, Deserialize)]
pub enum Period {
    Day,
    Week,
    Month,
    #[default]
    All,
}

impl Period {
    fn days(self) -> Option<i64> {
        match self {
            Period::Day => Some(1),
            Period::Week => Some(7),
            Period::Month => Some(30),
            Period::All => None,
        }
    }
}

/// Which of the captures are shown, as places in `shots`, newest first like `shots` itself.
pub fn shown(shots: &[Shot], s: &Settings, now: chrono::NaiveDateTime) -> Vec<usize> {
    let since = s.period.days().map(|d| now - chrono::TimeDelta::days(d));
    // A tag that was deleted can't be chosen any more.
    let tag = s.chosen_tag.as_ref().filter(|t| s.tags.contains(t));
    shots
        .iter()
        .enumerate()
        .filter(|(_, sh)| match (since, sh.when()) {
            (Some(since), Some(w)) => w >= since,
            _ => true,
        })
        .filter(|(_, sh)| match s.view_mode {
            ViewMode::All => true,
            ViewMode::Tags | ViewMode::Thumbnails => tag.is_some_and(|t| sh.tags.contains(t)),
        })
        .map(|(i, _)| i)
        .collect()
}

enum Job {
    Picture(String, Arc<RgbaImage>),
    Thumb(String),
}

/// A small preview that is ready to show.
pub struct Thumb {
    pub id: String,
    pub img: RgbaImage,
}

pub struct Store {
    dir: Option<PathBuf>,
    jobs: Option<Sender<Job>>,
    pub thumbs: Receiver<Thumb>,
    worker: Option<std::thread::JoinHandle<()>>,
    /// The latest pictures, so they open at once even while they are still being written.
    recent: Vec<(String, Arc<RgbaImage>)>,
}

/// The folder keeps the program's first name, so earlier captures and settings are still there.
pub fn default_dir() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os("SCREENSHOT_DATA") {
        return Some(d.into());
    }
    #[cfg(target_os = "macos")]
    return Some(PathBuf::from(std::env::var_os("HOME")?).join("Library/Application Support/Bildfang"));
    #[cfg(target_os = "windows")]
    return Some(PathBuf::from(std::env::var_os("APPDATA")?).join("Bildfang"));
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    return Some(PathBuf::from(std::env::var_os("HOME")?).join(".local/share/bildfang"));
}

/// Writes beside the target first, so a crash never leaves half a file.
fn write_safely(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    // The whole name stays in it: a capture's picture and marks are often written at the same time.
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)
}

pub fn encode_png(img: &RgbaImage) -> Result<Vec<u8>, String> {
    let mut out = std::io::Cursor::new(vec![]);
    img.write_to(&mut out, image::ImageFormat::Png).map_err(|e| e.to_string())?;
    Ok(out.into_inner())
}

fn thumb_of(img: &RgbaImage) -> RgbaImage {
    let k = (320.0 / img.width() as f32).min(200.0 / img.height() as f32).min(1.0);
    let (w, h) = ((img.width() as f32 * k).max(1.0) as u32, (img.height() as f32 * k).max(1.0) as u32);
    image::imageops::thumbnail(img, w, h)
}

impl Store {
    /// Without a folder nothing is written; that is how checks and tests run.
    pub fn open(dir: Option<PathBuf>, repaint: impl Fn() + Send + 'static) -> Self {
        if let Some(d) = &dir {
            let _ = std::fs::create_dir_all(d.join("Aufnahmen"));
        }
        let (jobs, todo) = channel::<Job>();
        let (done, thumbs) = channel();
        let shots = dir.as_ref().map(|d| d.join("Aufnahmen"));
        let worker = std::thread::spawn(move || {
            for job in todo {
                let (id, img) = match job {
                    Job::Picture(id, img) => {
                        let t = thumb_of(&img);
                        let _ = done.send(Thumb { id: id.clone(), img: t.clone() });
                        repaint();
                        if let Some(s) = &shots {
                            for (name, im) in [(format!("{id}.png"), &*img), (format!("{id}.klein.png"), &t)] {
                                if let Err(e) = encode_png(im).and_then(|b| write_safely(&s.join(name), &b).map_err(|e| e.to_string())) {
                                    eprintln!("Aufnahme konnte nicht gesichert werden: {e}");
                                }
                            }
                        }
                        continue;
                    }
                    Job::Thumb(id) => {
                        let Some(s) = &shots else { continue };
                        let small = image::open(s.join(format!("{id}.klein.png"))).map(|i| i.to_rgba8());
                        let img = match small {
                            Ok(i) => i,
                            Err(_) => match image::open(s.join(format!("{id}.png"))) {
                                Ok(i) => thumb_of(&i.to_rgba8()),
                                Err(_) => continue,
                            },
                        };
                        (id, img)
                    }
                };
                let _ = done.send(Thumb { id, img });
                repaint();
            }
        });
        Self { dir, jobs: Some(jobs), thumbs, worker: Some(worker), recent: vec![] }
    }

    fn shot_path(&self, name: String) -> Option<PathBuf> {
        self.dir.as_ref().map(|d| d.join("Aufnahmen").join(name))
    }

    pub fn load_settings(&self) -> Settings {
        let Some(path) = self.dir.as_ref().map(|d| d.join("einstellungen.json")) else { return Settings::default() };
        std::fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    pub fn save_settings(&self, s: &Settings) {
        if let (Some(d), Ok(b)) = (&self.dir, serde_json::to_vec_pretty(s)) {
            let _ = write_safely(&d.join("einstellungen.json"), &b);
        }
    }

    /// All captures, newest first.
    pub fn list(&self) -> Vec<Shot> {
        let Some(d) = &self.dir else { return vec![] };
        let mut v: Vec<Shot> = std::fs::read_dir(d.join("Aufnahmen"))
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
            .filter_map(|e| serde_json::from_slice(&std::fs::read(e.path()).ok()?).ok())
            .collect();
        v.sort_by(|a, b| b.id.cmp(&a.id));
        v
    }

    pub fn want_thumb(&self, id: &str) {
        if let Some(j) = &self.jobs {
            let _ = j.send(Job::Thumb(id.to_owned()));
        }
    }

    /// Writes a capture, new or with a changed picture.
    pub fn put(&mut self, shot: &Shot, img: Arc<RgbaImage>) {
        self.save_shot(shot);
        self.recent.retain(|(i, _)| *i != shot.id);
        self.recent.push((shot.id.clone(), img.clone()));
        if self.recent.len() > 6 {
            self.recent.remove(0);
        }
        if let Some(j) = &self.jobs {
            let _ = j.send(Job::Picture(shot.id.clone(), img));
        }
    }

    pub fn save_shot(&self, shot: &Shot) {
        if let (Some(p), Ok(b)) = (self.shot_path(format!("{}.json", shot.id)), serde_json::to_vec(shot)) {
            let _ = write_safely(&p, &b);
        }
    }

    /// The stored picture of a capture, if it is on the disk.
    pub fn file_of(&self, id: &str) -> Option<PathBuf> {
        self.shot_path(format!("{id}.png")).filter(|p| p.exists())
    }

    pub fn picture(&self, id: &str) -> Result<Arc<RgbaImage>, String> {
        if let Some((_, img)) = self.recent.iter().find(|(i, _)| i == id) {
            return Ok(img.clone());
        }
        let p = self.shot_path(format!("{id}.png")).ok_or("Kein Ordner")?;
        image::open(p).map(|i| Arc::new(i.to_rgba8())).map_err(|e| e.to_string())
    }

    /// Moves the picture to the system's wastebasket; the preview and the marks go with it.
    pub fn discard(&mut self, id: &str) -> Result<(), String> {
        self.recent.retain(|(i, _)| i != id);
        let files = [format!("{id}.png"), format!("{id}.klein.png"), format!("{id}.json")];
        let files: Vec<PathBuf> = files.into_iter().filter_map(|f| self.shot_path(f)).filter(|p| p.exists()).collect();
        #[allow(unused_mut)]
        let mut ctx = trash::TrashContext::default();
        #[cfg(target_os = "macos")]
        {
            use trash::macos::{DeleteMethod, TrashContextExtMacos};
            ctx.set_delete_method(DeleteMethod::NsFileManager);
        }
        ctx.delete_all(files).map_err(|e| e.to_string())
    }
}

impl Drop for Store {
    fn drop(&mut self) {
        // Finish writing before the program ends.
        self.jobs = None;
        if let Some(w) = self.worker.take() {
            let _ = w.join();
        }
    }
}
