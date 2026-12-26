//! Starting the program when the person logs in.
//!
//! macOS: a file in ~/Library/LaunchAgents that starts this program at login.
//! Windows: an entry under HKCU\...\CurrentVersion\Run.
//! Linux: a .desktop file in ~/.config/autostart.
//! Whether it is on is read from the system each time, so it can't disagree with it.
//! Started that way, the program gets `ARG` and waits in the menu bar without opening its window.

// Windows keeps it in the registry; the file helpers are only for the tests there.
#![cfg_attr(windows, allow(dead_code))]

use std::path::{Path, PathBuf};

/// Given to the program when the system starts it at login.
pub const ARG: &str = "--beim-anmelden";

fn home() -> Option<PathBuf> {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from)
}

/// Where the start entry lives, or None on Windows, where it is in the registry.
pub fn entry_file() -> Option<PathBuf> {
    if cfg!(target_os = "macos") {
        Some(home()?.join("Library/LaunchAgents/local.screenshot.plist"))
    } else if cfg!(windows) {
        None
    } else {
        Some(home()?.join(".config/autostart/screenshot.desktop"))
    }
}

fn escape_xml(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// The text of the start entry for the program at `exe`.
pub fn entry_text(exe: &Path) -> String {
    let exe = exe.to_string_lossy();
    if cfg!(target_os = "macos") {
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>Label</key>
	<string>local.screenshot</string>
	<key>ProgramArguments</key>
	<array>
		<string>{}</string>
		<string>{ARG}</string>
	</array>
	<key>RunAtLoad</key>
	<true/>
	<key>LimitLoadToSessionType</key>
	<string>Aqua</string>
	<key>ProcessType</key>
	<string>Interactive</string>
</dict>
</plist>
"#,
            escape_xml(&exe)
        )
    } else {
        format!("[Desktop Entry]\nType=Application\nName=Screenshot\nExec=\"{exe}\" {ARG}\nX-GNOME-Autostart-enabled=true\n")
    }
}

#[cfg(windows)]
mod registry {
    use std::os::windows::process::CommandExt;
    use std::process::Command;
    const KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
    /// Keeps a console window from flashing up.
    const NO_WINDOW: u32 = 0x0800_0000;

    fn reg(args: &[&str]) -> bool {
        Command::new("reg").args(args).creation_flags(NO_WINDOW).output().is_ok_and(|o| o.status.success())
    }
    pub fn is_on() -> bool {
        reg(&["query", KEY, "/v", "Screenshot"])
    }
    pub fn value() -> Option<String> {
        let out = Command::new("reg").args(["query", KEY, "/v", "Screenshot"]).creation_flags(NO_WINDOW).output().ok()?;
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        let line = text.lines().find(|l| l.contains("REG_SZ"))?;
        Some(line.split("REG_SZ").nth(1)?.trim().to_owned())
    }
    pub fn set(command: Option<&str>) -> bool {
        match command {
            Some(c) => reg(&["add", KEY, "/v", "Screenshot", "/t", "REG_SZ", "/d", c, "/f"]),
            None => !is_on() || reg(&["delete", KEY, "/v", "Screenshot", "/f"]),
        }
    }
}

pub fn is_on() -> bool {
    #[cfg(windows)]
    return registry::is_on();
    #[cfg(not(windows))]
    return entry_file().is_some_and(|f| f.exists());
}

/// Turns starting at login on or off for this copy of the program.
pub fn set(on: bool) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    #[cfg(windows)]
    {
        let command = format!("\"{}\" {ARG}", exe.display());
        if registry::set(on.then_some(command.as_str())) {
            Ok(())
        } else {
            Err("Windows hat den Eintrag abgelehnt.".into())
        }
    }
    #[cfg(not(windows))]
    {
        let file = entry_file().ok_or("Kein Benutzerordner gefunden.")?;
        write_entry(&file, on.then_some(exe.as_path())).map_err(|e| e.to_string())
    }
}

/// Writes or removes the start entry file.
pub fn write_entry(file: &Path, exe: Option<&Path>) -> std::io::Result<()> {
    match exe {
        Some(exe) => {
            if let Some(dir) = file.parent() {
                std::fs::create_dir_all(dir)?;
            }
            std::fs::write(file, entry_text(exe))
        }
        None if file.exists() => std::fs::remove_file(file),
        None => Ok(()),
    }
}

/// If it is on but points at another copy (the program was moved or updated), points it here.
pub fn follow_this_copy() {
    if !is_on() {
        return;
    }
    let Ok(exe) = std::env::current_exe() else { return };
    #[cfg(windows)]
    let stale = registry::value().is_none_or(|v| v != format!("\"{}\" {ARG}", exe.display()));
    #[cfg(not(windows))]
    let stale = entry_file().is_none_or(|f| std::fs::read_to_string(f).map_or(true, |t| t != entry_text(&exe)));
    if stale {
        let _ = set(true);
    }
}
