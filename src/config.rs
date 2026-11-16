//! Configuration and layout math.
//!
//! `%APPDATA%\Folders\config.json` is the single source of truth:
//!
//! ```json
//! {
//!   "root": "C:\\Users\\me\\Groups",
//!   "default_edge": "right",
//!   "autostart": false,
//!   "groups": [
//!     { "folder": "Work",  "edge": "right", "slot": 0, "anchor": null },
//!     { "folder": "Games", "edge": "right", "slot": 1,
//!       "anchor": { "x": 1200, "y": 300 } }
//!   ]
//! }
//! ```
//!
//! Every subfolder of `root` becomes a group automatically; the file only
//! stores where each one lives. Docked groups stack along an edge by `slot`;
//! a group with an `anchor` is free-floating at that work-area offset.

use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::RECT;
use windows::Win32::UI::WindowsAndMessaging::{
    SystemParametersInfoW, SPI_GETWORKAREA, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
};

use crate::util;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Edge {
    Right,
    Left,
    Bottom,
    Top,
}

/// Free tab position, stored as an offset from the work-area top-left so that
/// changes in monitor size or taskbar height keep the tab on screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Anchor {
    pub x: i32,
    pub y: i32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GroupCfg {
    pub folder: String,
    #[serde(default)]
    pub edge: Option<Edge>,
    #[serde(default)]
    pub slot: Option<usize>,
    /// `null` = docked to `edge` at `slot`; set = free position.
    #[serde(default)]
    pub anchor: Option<Anchor>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Config {
    pub root: String,
    #[serde(default)]
    pub default_edge: Option<Edge>,
    #[serde(default)]
    pub autostart: bool,
    #[serde(default)]
    pub groups: Vec<GroupCfg>,
}

pub const TAB_THICK: i32 = 38; // vertical tabs: width / horizontal tabs: height
pub const TAB_LONG: i32 = 116; // vertical tabs: height / horizontal tabs: width
pub const TAB_GAP: i32 = 10;
pub const TAB_START: i32 = 96; // distance from the top/left of the work area

pub const PANEL_COLS: i32 = 4;
pub const CELL_W: i32 = 84;
pub const CELL_H: i32 = 92;
pub const PANEL_PAD: i32 = 16;
pub const PANEL_HEADER: i32 = 62;

impl Default for Config {
    fn default() -> Self {
        Config {
            root: default_root().display().to_string(),
            default_edge: Some(Edge::Right),
            autostart: false,
            groups: Vec::new(),
        }
    }
}

fn default_root() -> PathBuf {
    let home = std::env::var("USERPROFILE").unwrap_or_else(|_| ".".into());
    PathBuf::from(home).join("Groups")
}

impl Config {
    pub fn position() -> PathBuf {
        util::appdata_dir().join("config.json")
    }

    pub fn load() -> Config {
        let path = Self::position();
        let mut cfg = match fs::read_to_string(&path) {
            Ok(s) => serde_json::from_str::<Config>(&s).unwrap_or_else(|e| {
                crate::log!("config.json is not valid ({e}); using defaults");
                Config::default()
            }),
            Err(_) => Config::default(),
        };

        if cfg.root.trim().is_empty() {
            cfg.root = default_root().display().to_string();
        }
        if cfg.default_edge.is_none() {
            cfg.default_edge = Some(Edge::Right);
        }

        let _ = fs::create_dir_all(&cfg.root);
        cfg.sync();
        cfg.save();
        cfg
    }

    pub fn save(&self) {
        let path = Self::position();
        if let Ok(text) = serde_json::to_string_pretty(self) {
            let _ = fs::write(path, text);
        }
    }

    pub fn root_path(&self) -> PathBuf {
        PathBuf::from(&self.root)
    }

    /// Add folders that appeared on disk, drop entries whose folder is gone.
    pub fn sync(&mut self) {
        let root = self.root_path();
        let mut on_disk: Vec<String> = Vec::new();
        if let Ok(rd) = fs::read_dir(&root) {
            for e in rd.flatten() {
                if e.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                    if let Some(n) = e.file_name().to_str() {
                        if !n.starts_with('.') {
                            on_disk.push(n.to_string());
                        }
                    }
                }
            }
        }
        on_disk.sort_by(|a, b| a.to_lowercase().cmp(&b.to_lowercase()));

        self.groups
            .retain(|g| on_disk.iter().any(|n| n == &g.folder));

        for name in on_disk {
            if self.groups.iter().any(|g| g.folder == name) {
                continue;
            }
            let edge = self.default_edge.unwrap_or(Edge::Right);
            let slot = self.next_slot(edge);
            self.groups.push(GroupCfg {
                folder: name,
                edge: Some(edge),
                slot: Some(slot),
                anchor: None,
            });
        }

        // Normalise missing edge/slot values.
        let default = self.default_edge.unwrap_or(Edge::Right);
        let mut used: Vec<(Edge, usize)> = Vec::new();
        for g in self.groups.iter_mut() {
            let e = g.edge.unwrap_or(default);
            g.edge = Some(e);
            let slot = match g.slot {
                Some(s) if !used.contains(&(e, s)) => s,
                _ => (0..).find(|s| !used.contains(&(e, *s))).unwrap_or(0),
            };
            g.slot = Some(slot);
            used.push((e, slot));
        }
        self.groups
            .sort_by_key(|g| (g.edge.unwrap_or(default) as u8, g.slot.unwrap_or(0)));
    }

    fn next_slot(&self, edge: Edge) -> usize {
        self.groups
            .iter()
            .filter(|g| g.edge.unwrap_or(self.default_edge.unwrap_or(Edge::Right)) == edge)
            .filter_map(|g| g.slot)
            .max()
            .map(|m| m + 1)
            .unwrap_or(0)
    }
}

pub fn work_area() -> RECT {
    let mut r = RECT::default();
    unsafe {
        let _ = SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some(&mut r as *mut RECT as *mut std::ffi::c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
    }
    r
}

pub fn is_vertical(edge: Edge) -> bool {
    matches!(edge, Edge::Right | Edge::Left)
}

/// Screen rect of the tab handle for `slot` on `edge`.
pub fn tab_rect(edge: Edge, slot: usize) -> RECT {
    let wa = work_area();
    let i = slot as i32;
    match edge {
        Edge::Right => RECT {
            left: wa.right - TAB_THICK,
            top: wa.top + TAB_START + i * (TAB_LONG + TAB_GAP),
            right: wa.right,
            bottom: wa.top + TAB_START + i * (TAB_LONG + TAB_GAP) + TAB_LONG,
        },
        Edge::Left => RECT {
            left: wa.left,
            top: wa.top + TAB_START + i * (TAB_LONG + TAB_GAP),
            right: wa.left + TAB_THICK,
            bottom: wa.top + TAB_START + i * (TAB_LONG + TAB_GAP) + TAB_LONG,
        },
        Edge::Bottom => RECT {
            left: wa.left + TAB_START + i * (TAB_LONG + TAB_GAP),
            top: wa.bottom - TAB_THICK,
            right: wa.left + TAB_START + i * (TAB_LONG + TAB_GAP) + TAB_LONG,
            bottom: wa.bottom,
        },
        Edge::Top => RECT {
            left: wa.left + TAB_START + i * (TAB_LONG + TAB_GAP),
            top: wa.top,
            right: wa.left + TAB_START + i * (TAB_LONG + TAB_GAP) + TAB_LONG,
            bottom: wa.top + TAB_THICK,
        },
    }
}

/// Screen rect of a freely anchored tab, clamped to the work area.
pub fn anchored_rect(a: Anchor) -> RECT {
    let wa = work_area();
    let max_x = (wa.right - TAB_THICK).max(wa.left);
    let max_y = (wa.bottom - TAB_LONG).max(wa.top);
    let x = (wa.left + a.x).clamp(wa.left, max_x);
    let y = (wa.top + a.y).clamp(wa.top, max_y);
    RECT {
        left: x,
        top: y,
        right: x + TAB_THICK,
        bottom: y + TAB_LONG,
    }
}

/// Anchor for a tab whose screen rect is `r` (used after dragging).
pub fn anchor_of(r: RECT) -> Anchor {
    let wa = work_area();
    let max_x = (wa.right - wa.left - TAB_THICK).max(0);
    let max_y = (wa.bottom - wa.top - TAB_LONG).max(0);
    Anchor {
        x: (r.left - wa.left).clamp(0, max_x),
        y: (r.top - wa.top).clamp(0, max_y),
    }
}

/// Keep a rect inside the work area, moving it as little as possible.
pub fn clamp_rect(mut r: RECT) -> RECT {
    let wa = work_area();
    if r.right - r.left > wa.right - wa.left {
        r.right = r.left + (wa.right - wa.left);
    }
    if r.bottom - r.top > wa.bottom - wa.top {
        r.bottom = r.top + (wa.bottom - wa.top);
    }
    if r.left < wa.left + 4 {
        let d = wa.left + 4 - r.left;
        r.left += d;
        r.right += d;
    }
    if r.right > wa.right - 4 {
        let d = r.right - (wa.right - 4);
        r.left -= d;
        r.right -= d;
    }
    if r.top < wa.top + 4 {
        let d = wa.top + 4 - r.top;
        r.top += d;
        r.bottom += d;
    }
    if r.bottom > wa.bottom - 4 {
        let d = r.bottom - (wa.bottom - 4);
        r.top -= d;
        r.bottom -= d;
    }
    r
}

pub fn panel_size(items: usize) -> (i32, i32) {
    let rows = ((items.max(1) as i32) + PANEL_COLS - 1) / PANEL_COLS;
    let wa = work_area();
    let w = PANEL_COLS * CELL_W + PANEL_PAD * 2;
    let h = (PANEL_HEADER + rows * CELL_H + PANEL_PAD)
        .min(wa.bottom - wa.top - 90)
        .max(PANEL_HEADER + CELL_H + PANEL_PAD);
    (w, h)
}

/// Panel next to a free tab: it opens towards the side with more room.
pub fn panel_rect_free(tab: RECT, size: (i32, i32)) -> RECT {
    let wa = work_area();
    let (w, h) = size;
    let cx = (tab.left + tab.right) / 2;
    let cy = (tab.top + tab.bottom) / 2;
    let room_left = cx - wa.left;
    let room_right = wa.right - cx;
    let room_top = cy - wa.top;
    let room_bottom = wa.bottom - cy;

    let r = if room_left.max(room_right) >= w + 12 {
        let left = if room_left >= room_right {
            tab.left - w - 8
        } else {
            tab.right + 8
        };
        RECT {
            left,
            top: tab.top - 24,
            right: left + w,
            bottom: tab.top - 24 + h,
        }
    } else {
        let top = if room_bottom >= room_top {
            tab.bottom + 8
        } else {
            tab.top - h - 8
        };
        let left = tab.left - (w - TAB_THICK) / 2;
        RECT {
            left,
            top,
            right: left + w,
            bottom: top + h,
        }
    };
    clamp_rect(r)
}

/// Panel sits next to its tab, clamped inside the work area.
pub fn panel_rect(edge: Edge, tab: RECT, size: (i32, i32)) -> RECT {
    let (w, h) = size;
    let r = match edge {
        Edge::Right => RECT {
            left: tab.left - w - 8,
            top: tab.top - 24,
            right: tab.left - 8,
            bottom: tab.top - 24 + h,
        },
        Edge::Left => RECT {
            left: tab.right + 8,
            top: tab.top - 24,
            right: tab.right + 8 + w,
            bottom: tab.top - 24 + h,
        },
        Edge::Bottom => RECT {
            left: tab.left - w / 2 + TAB_LONG / 2,
            top: tab.top - h - 8,
            right: tab.left - w / 2 + TAB_LONG / 2 + w,
            bottom: tab.top - 8,
        },
        Edge::Top => RECT {
            left: tab.left - w / 2 + TAB_LONG / 2,
            top: tab.bottom + 8,
            right: tab.left - w / 2 + TAB_LONG / 2 + w,
            bottom: tab.bottom + 8 + h,
        },
    };
    clamp_rect(r)
}
