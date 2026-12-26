//! Everything that talks to the operating system: screens, windows, grabbing pixels,
//! permission, focus and the share menu.

use eframe::egui::Rect;

#[derive(Clone, Debug)]
pub struct Screen {
    /// Position and size in desktop points.
    pub rect: Rect,
}

#[derive(Clone, Debug)]
pub struct Win {
    pub id: u32,
    pub rect: Rect,
    pub app: String,
}

#[cfg(target_os = "macos")]
pub use mac::*;
#[cfg(not(target_os = "macos"))]
pub use other::*;

#[cfg(target_os = "macos")]
mod mac {
    use super::{Screen, Win};
    use eframe::egui::{pos2, vec2, Pos2, Rect};
    use image::RgbaImage;
    use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol, ProtocolObject};
    use objc2::{define_class, msg_send, rc::Retained, AnyThread, MainThreadMarker, MainThreadOnly};
    use objc2_app_kit::*;
    use objc2_core_foundation::{CFArray, CFRetained, CGPoint, CGRect, CGSize};
    use objc2_core_graphics::*;
    use objc2_foundation::{
        NSArray, NSData, NSDictionary, NSNumber, NSPoint, NSProcessInfo, NSRect, NSRectEdge, NSSize, NSString, NSURL,
    };
    use std::ffi::c_void;

    pub const CAN_SHARE: bool = true;

    type Dict = NSDictionary<NSString, AnyObject>;

    fn to_rect(r: CGRect) -> Rect {
        Rect::from_min_size(
            pos2(r.origin.x as f32, r.origin.y as f32),
            vec2(r.size.width as f32, r.size.height as f32),
        )
    }

    fn to_cg(r: Rect) -> CGRect {
        CGRect {
            origin: CGPoint { x: r.min.x as f64, y: r.min.y as f64 },
            size: CGSize { width: r.width() as f64, height: r.height() as f64 },
        }
    }

    fn main_height() -> f64 {
        CGDisplayBounds(CGMainDisplayID()).size.height
    }

    pub fn screens() -> Vec<Screen> {
        let mut ids = [0u32; 16];
        let mut n = 0u32;
        unsafe { CGGetActiveDisplayList(16, ids.as_mut_ptr(), &mut n) };
        ids[..n as usize].iter().map(|id| Screen { rect: to_rect(CGDisplayBounds(*id)) }).collect()
    }

    pub fn cursor() -> Pos2 {
        let p = NSEvent::mouseLocation();
        pos2(p.x as f32, (main_height() - p.y) as f32)
    }

    pub fn shift_down() -> bool {
        NSEvent::modifierFlags_class().contains(NSEventModifierFlags::Shift)
    }

    struct RawWin {
        win: Win,
        pid: i32,
        layer: i32,
        alpha: f64,
    }

    fn num(d: &Dict, k: &str) -> Option<f64> {
        d.objectForKey(&NSString::from_str(k))?.downcast::<NSNumber>().ok().map(|n| n.doubleValue())
    }

    fn text(d: &Dict, k: &str) -> String {
        d.objectForKey(&NSString::from_str(k))
            .and_then(|o| o.downcast::<NSString>().ok())
            .map(|s| s.to_string())
            .unwrap_or_default()
    }

    /// All windows on screen, front to back.
    fn raw_windows() -> Vec<RawWin> {
        let Some(list) = CGWindowListCopyWindowInfo(CGWindowListOption::OptionOnScreenOnly, 0) else {
            return vec![];
        };
        // CFArray, CFDictionary, CFNumber and CFString are toll-free bridged to their NS twins.
        let list: &NSArray<Dict> = unsafe { &*(CFRetained::as_ptr(&list).as_ptr() as *const NSArray<Dict>) };
        list.iter()
            .filter_map(|d| {
                let b = d.objectForKey(&NSString::from_str("kCGWindowBounds"))?;
                let b: Retained<Dict> = unsafe { Retained::cast_unchecked(b) };
                let rect = Rect::from_min_size(
                    pos2(num(&b, "X")? as f32, num(&b, "Y")? as f32),
                    vec2(num(&b, "Width")? as f32, num(&b, "Height")? as f32),
                );
                Some(RawWin {
                    win: Win {
                        id: num(&d, "kCGWindowNumber")? as u32,
                        rect,
                        app: text(&d, "kCGWindowOwnerName"),
                    },
                    pid: num(&d, "kCGWindowOwnerPID")? as i32,
                    layer: num(&d, "kCGWindowLayer").unwrap_or(0.0) as i32,
                    alpha: num(&d, "kCGWindowAlpha").unwrap_or(1.0),
                })
            })
            .collect()
    }

    /// Windows a person would want to pick: normal, floating and dialog windows of other apps.
    pub fn windows() -> Vec<Win> {
        let me = std::process::id() as i32;
        raw_windows()
            .into_iter()
            .filter(|w| {
                w.pid != me
                    && matches!(w.layer, 0 | 3 | 8 | 101)
                    && w.alpha > 0.05
                    && w.win.rect.width() >= 40.0
                    && w.win.rect.height() >= 30.0
            })
            .map(|w| w.win)
            .collect()
    }

    /// Redraws the picture into plain sRGB bytes, so colours stay right on wide-gamut screens.
    pub(super) fn to_rgba(img: &CGImage) -> Result<RgbaImage, String> {
        let (w, h) = (CGImage::width(Some(img)), CGImage::height(Some(img)));
        if w == 0 || h == 0 {
            return Err("Die Aufnahme war leer.".into());
        }
        let mut buf = vec![0u8; w * h * 4];
        {
            let space = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB })).ok_or("Farbraum fehlt")?;
            let ctx = unsafe {
                CGBitmapContextCreate(
                    buf.as_mut_ptr() as *mut c_void,
                    w,
                    h,
                    8,
                    w * 4,
                    Some(&space),
                    CGImageAlphaInfo::PremultipliedLast.0,
                )
            }
            .ok_or("Bild konnte nicht angelegt werden")?;
            CGContext::draw_image(
                Some(&ctx),
                CGRect { origin: CGPoint { x: 0.0, y: 0.0 }, size: CGSize { width: w as f64, height: h as f64 } },
                Some(img),
            );
        }
        for p in buf.chunks_exact_mut(4) {
            let a = p[3] as u32;
            if a != 0 && a != 255 {
                for c in &mut p[..3] {
                    *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
                }
            }
        }
        RgbaImage::from_raw(w as u32, h as u32, buf).ok_or_else(|| "Bildgröße passt nicht".into())
    }

    // The replacement for these two calls only works asynchronously and can't leave out single
    // windows as simply; they still work on current systems.
    /// Grabs a part of the desktop. The program's own windows are left out.
    #[allow(deprecated)]
    pub fn grab(rect: Rect) -> Result<RgbaImage, String> {
        let me = std::process::id() as i32;
        let mut ids: Vec<*const c_void> =
            raw_windows().iter().filter(|w| w.pid != me).map(|w| w.win.id as usize as *const c_void).collect();
        let arr = unsafe { CFArray::new(None, ids.as_mut_ptr(), ids.len() as isize, std::ptr::null()) }
            .ok_or("Fensterliste fehlt")?;
        let img = unsafe { CGWindowListCreateImageFromArray(to_cg(rect), &arr, CGWindowImageOption::BestResolution) }
            .ok_or("Der Bildschirm konnte nicht aufgenommen werden.")?;
        to_rgba(&img)
    }

    /// Grabs one window on its own, even where other windows cover it.
    #[allow(deprecated)]
    pub fn grab_window(win: &Win) -> Result<RgbaImage, String> {
        let img = CGWindowListCreateImage(
            to_cg(win.rect),
            CGWindowListOption::OptionIncludingWindow,
            win.id,
            CGWindowImageOption::BoundsIgnoreFraming | CGWindowImageOption::BestResolution,
        )
        .ok_or("Das Fenster konnte nicht aufgenommen werden.")?;
        to_rgba(&img)
    }

    pub fn has_access() -> bool {
        CGPreflightScreenCaptureAccess()
    }

    pub fn request_access() {
        CGRequestScreenCaptureAccess();
        let url = NSString::from_str("x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture");
        if let Some(url) = NSURL::URLWithString(&url) {
            NSWorkspace::sharedWorkspace().openURL(&url);
        }
    }

    fn app() -> Option<Retained<NSApplication>> {
        MainThreadMarker::new().map(NSApplication::sharedApplication)
    }

    fn window(title: &str) -> Option<Retained<NSWindow>> {
        app()?.windows().iter().find(|w| w.title().to_string() == title)
    }

    /// The app in front, unless it is this one.
    pub fn front_app() -> Option<i32> {
        let pid = NSWorkspace::sharedWorkspace().frontmostApplication()?.processIdentifier();
        (pid != std::process::id() as i32).then_some(pid)
    }

    pub fn activate_app(pid: i32) {
        if let Some(a) = NSRunningApplication::runningApplicationWithProcessIdentifier(pid) {
            a.activateWithOptions(NSApplicationActivationOptions::empty());
        }
    }

    #[allow(deprecated)]
    pub fn activate_self() {
        if let Some(a) = app() {
            a.activateIgnoringOtherApps(true);
        }
    }

    pub fn show_main(title: &str) {
        if let Some(a) = app() {
            if a.isHidden() {
                a.unhide(None);
            }
        }
        if let Some(w) = window(title) {
            if w.isMiniaturized() {
                w.deminiaturize(None);
            }
            w.makeKeyAndOrderFront(None);
        }
        activate_self();
    }

    pub fn hide_app() {
        if let Some(a) = app() {
            a.hide(None);
        }
    }

    pub fn is_hidden() -> bool {
        app().is_some_and(|a| a.isHidden())
    }

    pub fn unhide_quietly() {
        if let Some(a) = app() {
            a.unhideWithoutActivation();
        }
    }

    /// Puts a selection window above the menu bar and the Dock, on whatever space is showing.
    /// Returns false while the window doesn't exist yet.
    pub fn raise_overlay(title: &str, rect: Rect, key: bool) -> bool {
        let Some(w) = window(title) else { return false };
        w.setAnimationBehavior(NSWindowAnimationBehavior::None);
        w.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::FullScreenAuxiliary
                | NSWindowCollectionBehavior::Stationary,
        );
        w.setLevel(1000);
        let frame = NSRect {
            origin: NSPoint { x: rect.min.x as f64, y: main_height() - rect.max.y as f64 },
            size: NSSize { width: rect.width() as f64, height: rect.height() as f64 },
        };
        w.setFrame_display(frame, true);
        if key {
            w.makeKeyAndOrderFront(None);
        } else {
            w.orderFrontRegardless();
        }
        true
    }

    /// Opens the system's share menu (Mail, AirDrop, Messages ...) next to a button.
    pub fn share(path: &std::path::Path, main_title: &str, anchor: Rect) {
        let Some(view) = window(main_title).and_then(|w| w.contentView()) else { return };
        let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
        let items = NSArray::from_retained_slice(&[url]);
        let items: Retained<NSArray> = unsafe { Retained::cast_unchecked(items) };
        let picker = unsafe { NSSharingServicePicker::initWithItems(NSSharingServicePicker::alloc(), &items) };
        let r = NSRect {
            origin: NSPoint { x: anchor.min.x as f64, y: anchor.min.y as f64 },
            size: NSSize { width: anchor.width() as f64, height: anchor.height() as f64 },
        };
        picker.showRelativeToRect_ofView_preferredEdge(r, &view, NSRectEdge::MaxY);
    }

    define_class!(
        /// Tells the system that files dragged out of the window are to be copied.
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        #[name = "ScreenshotDragSource"]
        struct DragSource;

        unsafe impl NSObjectProtocol for DragSource {}

        unsafe impl NSDraggingSource for DragSource {
            #[unsafe(method(draggingSession:sourceOperationMaskForDraggingContext:))]
            fn operations(&self, _: &NSDraggingSession, context: NSDraggingContext) -> NSDragOperation {
                // Dropping a picture back onto this window does nothing.
                if context == NSDraggingContext::OutsideApplication {
                    NSDragOperation::Copy
                } else {
                    NSDragOperation::None
                }
            }
        }
    );

    /// Starts dragging a file out of the window, with a small picture under the pointer.
    pub fn drag_file(path: &std::path::Path, main_title: &str, preview: &[u8]) -> bool {
        thread_local! {
            // The system doesn't keep the source alive itself.
            static SOURCE: std::cell::OnceCell<Retained<DragSource>> = const { std::cell::OnceCell::new() };
        }
        let Some(mtm) = MainThreadMarker::new() else { return false };
        let Some(win) = window(main_title) else { return false };
        let Some(view) = win.contentView() else { return false };
        let spot = win.mouseLocationOutsideOfEventStream();
        let Some(event) = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
            NSEventType::LeftMouseDragged,
            spot,
            NSEventModifierFlags::empty(),
            NSProcessInfo::processInfo().systemUptime(),
            win.windowNumber(),
            None,
            0,
            1,
            1.0,
        ) else {
            return false;
        };
        let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
        let item = NSDraggingItem::initWithPasteboardWriter(NSDraggingItem::alloc(), ProtocolObject::from_ref(&*url));
        if let Some(img) = NSImage::initWithData(NSImage::alloc(), &NSData::with_bytes(preview)) {
            let size = img.size();
            let at = view.convertPoint_fromView(spot, None);
            let origin = NSPoint { x: at.x - size.width * 0.5, y: at.y - size.height * 0.5 };
            unsafe { item.setDraggingFrame_contents(NSRect { origin, size }, Some(&img)) };
        }
        let source = SOURCE.with(|s| {
            s.get_or_init(|| unsafe { msg_send![super(DragSource::alloc(mtm).set_ivars(())), init] }).clone()
        });
        let items = NSArray::from_retained_slice(&[item]);
        view.beginDraggingSessionWithItems_event_source(&items, &event, ProtocolObject::from_ref(&*source));
        true
    }

    /// Hands a file to another program, given by name or by where it is.
    pub fn open_in(program: &str, path: &std::path::Path) -> bool {
        std::process::Command::new("/usr/bin/open")
            .arg("-a")
            .arg(program)
            .arg(path)
            .output()
            .is_ok_and(|o| o.status.success())
    }

    pub const REVEAL: &str = "Im Finder anzeigen";

    /// Opens the folder a file is in, with the file selected.
    pub fn reveal(path: &std::path::Path) -> bool {
        std::process::Command::new("/usr/bin/open").arg("-R").arg(path).output().is_ok_and(|o| o.status.success())
    }

    pub fn play_sound() {
        if let Some(s) = NSSound::soundNamed(&NSString::from_str("Pop")) {
            s.play();
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod other {
    use super::{Screen, Win};
    use eframe::egui::{pos2, vec2, Pos2, Rect};
    use image::RgbaImage;

    pub const CAN_SHARE: bool = false;

    fn mon_rect(m: &xcap::Monitor) -> Rect {
        Rect::from_min_size(
            pos2(m.x().unwrap_or(0) as f32, m.y().unwrap_or(0) as f32),
            vec2(m.width().unwrap_or(0) as f32, m.height().unwrap_or(0) as f32),
        )
    }

    pub fn screens() -> Vec<Screen> {
        xcap::Monitor::all().unwrap_or_default().iter().map(|m| Screen { rect: mon_rect(m) }).collect()
    }

    pub fn cursor() -> Pos2 {
        screens().first().map(|s| s.rect.center()).unwrap_or(Pos2::ZERO)
    }

    pub fn shift_down() -> bool {
        false
    }

    pub fn windows() -> Vec<Win> {
        let me = std::process::id();
        xcap::Window::all()
            .unwrap_or_default()
            .iter()
            .filter(|w| w.pid().map_or(true, |p| p != me) && !w.is_minimized().unwrap_or(false))
            .filter_map(|w| {
                Some(Win {
                    id: w.id().ok()?,
                    rect: Rect::from_min_size(
                        pos2(w.x().ok()? as f32, w.y().ok()? as f32),
                        vec2(w.width().ok()? as f32, w.height().ok()? as f32),
                    ),
                    app: w.app_name().unwrap_or_default(),
                })
            })
            .collect()
    }

    pub fn grab(rect: Rect) -> Result<RgbaImage, String> {
        let all = xcap::Monitor::all().map_err(|e| e.to_string())?;
        let m = all.iter().find(|m| mon_rect(m).contains(rect.center())).ok_or("Kein Bildschirm gefunden")?;
        let r = mon_rect(m);
        let img = m.capture_image().map_err(|e| e.to_string())?;
        let s = img.width() as f32 / r.width();
        let a = ((rect.min - r.min) * s).max(vec2(0.0, 0.0));
        let (w, h) = ((rect.width() * s) as u32, (rect.height() * s) as u32);
        Ok(image::imageops::crop_imm(&img, a.x as u32, a.y as u32, w, h).to_image())
    }

    pub fn grab_window(win: &Win) -> Result<RgbaImage, String> {
        xcap::Window::all()
            .map_err(|e| e.to_string())?
            .iter()
            .find(|w| w.id().ok() == Some(win.id))
            .ok_or("Fenster nicht gefunden")?
            .capture_image()
            .map_err(|e| e.to_string())
    }

    pub fn has_access() -> bool {
        true
    }
    pub fn request_access() {}
    pub fn front_app() -> Option<i32> {
        None
    }
    pub fn activate_app(_: i32) {}
    pub fn activate_self() {}
    pub fn show_main(_: &str) {}
    pub fn hide_app() {}
    pub fn is_hidden() -> bool {
        false
    }
    pub fn unhide_quietly() {}
    pub fn raise_overlay(_: &str, _: Rect, _: bool) -> bool {
        true
    }
    pub fn share(_: &std::path::Path, _: &str, _: Rect) {}
    pub fn drag_file(_: &std::path::Path, _: &str, _: &[u8]) -> bool {
        false
    }
    pub fn open_in(program: &str, path: &std::path::Path) -> bool {
        std::process::Command::new(program).arg(path).spawn().is_ok()
    }
    pub const REVEAL: &str = if cfg!(windows) { "Im Explorer anzeigen" } else { "Im Ordner anzeigen" };
    /// Opens the folder a file is in, with the file selected where the system can.
    pub fn reveal(path: &std::path::Path) -> bool {
        if cfg!(windows) {
            let mut select = std::ffi::OsString::from("/select,");
            select.push(path);
            // Explorer reports failure even when it worked, so only starting counts.
            std::process::Command::new("explorer").arg(select).spawn().is_ok()
        } else {
            let dir = path.parent().unwrap_or(path);
            std::process::Command::new("xdg-open").arg(dir).spawn().is_ok()
        }
    }
    pub fn play_sound() {}
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use objc2_core_graphics::*;

    #[test]
    fn pictures_keep_their_orientation_and_colours() {
        let (w, h) = (7usize, 5usize);
        let mut src: Vec<u8> =
            (0..w * h).flat_map(|i| [(i * 7) as u8, 255 - (i * 5) as u8, (i % 3 * 80) as u8, 255]).collect();
        let want = src.clone();
        let space = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB })).unwrap();
        let info = CGImageAlphaInfo::PremultipliedLast.0;
        let ctx = unsafe { CGBitmapContextCreate(src.as_mut_ptr().cast(), w, h, 8, w * 4, Some(&space), info) }.unwrap();
        let img = CGBitmapContextCreateImage(Some(&ctx)).unwrap();
        assert_eq!(super::mac::to_rgba(&img).unwrap().into_raw(), want);
    }
}
