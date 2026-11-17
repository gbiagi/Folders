//! Optional logging. The release build is a `windows` subsystem binary, so it
//! has no console: set `FOLDERS_LOG=1` to append to `folders.log` next to the
//! config (`%APPDATA%\Folders`, or the exe's folder in portable mode).

use std::io::Write;

pub fn enabled() -> bool {
    std::env::var_os("FOLDERS_LOG").is_some()
}

pub fn line(args: std::fmt::Arguments) {
    if !enabled() {
        return;
    }
    let path = crate::config::config_dir().join("folders.log");
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = writeln!(f, "{args}");
    }
}
