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
//!     { "folder": "Work",  "edge": "right", "slot": 0, "anchor": null,
//!       "opacity": 75, "color": null },
//!     { "folder": "Games", "edge": "right", "slot": 1,
//!       "anchor": { "x": 1200, "y": 300 }, "opacity": 60, "color": "#E8B23D",
//!       "cols": 8,
//!       "style": { "shape": "pill", "font": "Arial", "size": 14,
//!                  "bold": false, "align": "start" } }
//!   ]
//! }
//! ```
//!
//! Every subfolder of `root` becomes a group automatically; the file only
//! stores where each one lives. Docked groups stack along an edge by `slot`;
//! a group with an `anchor` is free-floating at that work-area offset.
//!
//! `cols` is how many icons the open panel shows per row. Dragging the panel's
//! outer edge rewrites it, so the grid keeps the width the user chose.
//!
//! A free tab is horizontal by default. It turns vertical (and snaps flush) when
//! dropped against the left or right edge of the work area; that is derived from
//! `anchor`, so no screen state has to be tracked.
//!
//! If a file named `folders.portable` sits next to the executable, the config is
//! read from and written to that folder instead of `%APPDATA%\Folders`.

use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::{COLORREF, RECT};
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

/// Corner treatment of a tab handle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Shape {
    Square,
    #[default]
    Rounded,
    Pill,
}

/// Where the name sits along the tab's long side. `Start` is top for vertical
/// tabs and the leading edge for horizontal ones.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Align {
    Start,
    #[default]
    Center,
    End,
}

/// Per-group look of the tab handle. Every field has a default so old configs
/// and hand-edited ones stay valid.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TabStyle {
    pub shape: Shape,
    pub font: String,
    pub size: i32,
    pub bold: bool,
    pub align: Align,
}

impl Default for TabStyle {
    fn default() -> Self {
        TabStyle {
            shape: Shape::Rounded,
            font: "Segoe UI".to_string(),
            size: 13,
            bold: true,
            align: Align::Center,
        }
    }
}

impl TabStyle {
    pub fn is_default(&self) -> bool {
        *self == TabStyle::default()
    }

    /// Clamp values that came from a hand-edited config file.
    pub fn normalized(mut self) -> TabStyle {
        self.size = self.size.clamp(MIN_FONT, MAX_FONT);
        self.font = self.font.trim().to_string();
        if self.font.is_empty() || self.font.chars().count() > 64 {
            self.font = TabStyle::default().font;
        }
        self
    }

    /// Corner radius for a tab of this size, in pixels.
    pub fn radius(&self, w: i32, h: i32) -> i32 {
        match self.shape {
            Shape::Square => 0,
            Shape::Rounded => 10.min(w.min(h) / 2),
            Shape::Pill => w.min(h) / 2,
        }
    }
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
    /// Opacity of the collapsed tab, 30..100 percent. `null` = default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opacity: Option<u8>,
    /// Tab accent colour as `#rrggbb`. `null` = derived from the slot.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// Columns in the open panel's grid. `null` = `DEFAULT_COLS`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cols: Option<i32>,
    /// Tab shape, font, size and alignment. Omitted while the defaults apply.
    #[serde(default, skip_serializing_if = "TabStyle::is_default")]
    pub style: TabStyle,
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

/// How close to the left/right edge a dropped tab has to be to stand vertical.
pub const EDGE_SNAP: i32 = 48;

/// Opacity of a collapsed tab, in percent, unless the group overrides it.
pub const DEFAULT_OPACITY: u8 = 75;
pub const MIN_OPACITY: u8 = 30;
pub const MAX_OPACITY: u8 = 100;

/// Accepted tab-label font sizes, in pixels.
pub const MIN_FONT: i32 = 9;
pub const MAX_FONT: i32 = 18;

/// Fonts offered by the editor. Any installed family works in the config file.
pub const FONTS: [&str; 4] = ["Segoe UI", "Arial", "Consolas", "Georgia"];

pub const DEFAULT_COLS: i32 = 4;
pub const MIN_COLS: i32 = 1;
pub const MAX_COLS: i32 = 12;
pub const CELL_W: i32 = 84;
pub const CELL_H: i32 = 92;
pub const PANEL_PAD: i32 = 16;
pub const PANEL_HEADER: i32 = 62;

/// Width of the draggable band along a panel's vertical edge.
pub const PANEL_GRIP: i32 = 8;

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

/// Folder that holds `config.json` and `folders.log`: next to the exe when a
/// `folders.portable` marker sits there, `%APPDATA%\Folders` otherwise. Resolved
/// once per process, so logging costs nothing.
pub fn config_dir() -> &'static std::path::Path {
    static DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    DIR.get_or_init(|| {
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                if dir.join("folders.portable").exists() {
                    return dir.to_path_buf();
                }
            }
        }
        util::appdata_dir()
    })
}

impl Config {
    pub fn position() -> PathBuf {
        config_dir().join("config.json")
    }

    pub fn load() -> Config {
        let path = Self::position();
        let mut cfg = match fs::read_to_string(&path) {
            Ok(s) => match serde_json::from_str::<Config>(&s) {
                Ok(c) => c,
                Err(e) => {
                    // Keep the unreadable file: `save` below would otherwise
                    // replace the user's layout with defaults.
                    let bad = path.with_file_name("config.invalid.json");
                    let _ = fs::write(&bad, &s);
                    crate::log!(
                        "config.json is not valid ({e}); a copy is at {}",
                        bad.display()
                    );
                    Config::default()
                }
            },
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
                opacity: None,
                color: None,
                cols: None,
                style: TabStyle::default(),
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

/// Parse a `#rrggbb` colour (the `#` is optional) into a `COLORREF`.
pub fn parse_hex(s: &str) -> Option<COLORREF> {
    let s = s.trim().trim_start_matches('#');
    if s.len() != 6 {
        return None;
    }
    let v = u32::from_str_radix(s, 16).ok()?;
    let (r, g, b) = (
        ((v >> 16) & 0xFF) as u32,
        ((v >> 8) & 0xFF) as u32,
        (v & 0xFF) as u32,
    );
    Some(COLORREF(r | (g << 8) | (b << 16)))
}

/// `#rrggbb` for a `COLORREF`.
pub fn hex_of(c: COLORREF) -> String {
    format!(
        "#{:02X}{:02X}{:02X}",
        c.0 & 0xFF,
        (c.0 >> 8) & 0xFF,
        (c.0 >> 16) & 0xFF
    )
}

pub fn is_vertical(edge: Edge) -> bool {
    matches!(edge, Edge::Right | Edge::Left)
}

/// Width and height of a tab handle in the given orientation.
pub fn tab_size(vertical: bool) -> (i32, i32) {
    if vertical {
        (TAB_THICK, TAB_LONG)
    } else {
        (TAB_LONG, TAB_THICK)
    }
}

/// True when a free tab at `a.x` (work-area offset) belongs against a vertical
/// edge. The zone is measured with the long side, so a horizontal tab touching
/// the edge counts as well.
pub fn free_is_vertical(a: Anchor) -> bool {
    let wa = work_area();
    let width = wa.right - wa.left;
    a.x <= EDGE_SNAP || a.x + TAB_LONG >= width - EDGE_SNAP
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
    let (w, h) = tab_size(free_is_vertical(a));
    let max_x = (wa.right - w).max(wa.left);
    let max_y = (wa.bottom - h).max(wa.top);
    let x = (wa.left + a.x).clamp(wa.left, max_x);
    let y = (wa.top + a.y).clamp(wa.top, max_y);
    RECT {
        left: x,
        top: y,
        right: x + w,
        bottom: y + h,
    }
}

/// Anchor for a tab dropped as screen rect `r`.
///
/// A drop against the left or right work-area edge snaps flush and becomes
/// vertical; anywhere else the tab stays horizontal where it was dropped.
/// Pure arithmetic on the final mouse position: nothing is polled.
pub fn drop_anchor(r: RECT) -> Anchor {
    let wa = work_area();
    let width = wa.right - wa.left;
    let height = wa.bottom - wa.top;
    let mut x = r.left - wa.left;
    let y = r.top - wa.top;

    let vertical = x <= EDGE_SNAP || x + TAB_LONG >= width - EDGE_SNAP;
    if vertical {
        x = if x <= EDGE_SNAP { 0 } else { width - TAB_THICK };
    }

    let (w, h) = tab_size(vertical);
    Anchor {
        x: x.clamp(0, (width - w).max(0)),
        y: y.clamp(0, (height - h).max(0)),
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

/// Widest grid that still fits the current work area.
pub fn max_cols() -> i32 {
    let wa = work_area();
    let usable = (wa.right - wa.left) - PANEL_PAD * 2 - 16;
    (usable / CELL_W).clamp(MIN_COLS, MAX_COLS)
}

pub fn clamp_cols(cols: i32) -> i32 {
    cols.clamp(MIN_COLS, max_cols())
}

/// Column count that best matches a panel width, so a drag snaps to cells.
pub fn cols_for_width(width: i32) -> i32 {
    let cells = (width - PANEL_PAD * 2).max(0);
    clamp_cols((cells + CELL_W / 2) / CELL_W)
}

pub fn panel_width(cols: i32) -> i32 {
    clamp_cols(cols) * CELL_W + PANEL_PAD * 2
}

pub fn panel_size(items: usize, cols: i32) -> (i32, i32) {
    let cols = clamp_cols(cols);
    let rows = ((items.max(1) as i32) + cols - 1) / cols;
    let wa = work_area();
    let w = panel_width(cols);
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
        let left = tab.left - (w - (tab.right - tab.left)) / 2;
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
