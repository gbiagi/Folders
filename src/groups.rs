//! Group folder scanning.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use std::os::windows::fs::MetadataExt;

pub struct Item {
    pub name: String,
    pub path: PathBuf,
    pub is_dir: bool,
    pub icon: isize,
}

pub struct Scan {
    pub items: Vec<Item>,
    pub stamp: Option<SystemTime>,
}

pub fn scan(dir: &Path) -> Scan {
    let stamp = std::fs::metadata(dir).and_then(|m| m.modified()).ok();
    let mut items: Vec<Item> = Vec::new();

    if let Ok(rd) = std::fs::read_dir(dir) {
        for entry in rd.flatten() {
            let name = match entry.file_name().to_str() {
                Some(n) => n.to_string(),
                None => continue,
            };
            if name.starts_with('.') || name.eq_ignore_ascii_case("desktop.ini") {
                continue;
            }
            let path = entry.path();
            let meta = match entry.metadata() {
                Ok(m) => m,
                Err(_) => continue,
            };
            if meta.file_attributes() & 0x2 != 0 {
                // FILE_ATTRIBUTE_HIDDEN
                continue;
            }
            // Hide the extension exactly like the desktop does for shortcuts.
            let display = match path.extension().and_then(|e| e.to_str()) {
                Some(ext) if ext.eq_ignore_ascii_case("lnk") || ext.eq_ignore_ascii_case("url") => {
                    path.file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or(&name)
                        .to_string()
                }
                _ => name.clone(),
            };
            items.push(Item {
                name: display,
                path,
                is_dir: meta.is_dir(),
                icon: 0,
            });
        }
    }

    items.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });

    Scan { items, stamp }
}
