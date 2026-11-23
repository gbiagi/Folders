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
//!       "monitor": null, "opacity": 75, "color": null },
//!     { "folder": "Games", "edge": "right", "slot": 1,
//!       "anchor": { "x": 1200, "y": 300 }, "monitor": "\\\\.\\DISPLAY2",
//!       "opacity": 60, "color": "#E8B23D", "cols": 8,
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
//! `monitor` names the display a group lives on (`None` is the primary), so
//! each screen keeps its own dock stacks and free positions. The work area is
//! that display's usable rectangle: taskbars and appbars are already removed.
//!
//! Layout lengths are authored at 96 dpi and multiplied by the display's
//! effective DPI, so a tab keeps its physical size on a 100 % and a 150 % screen.
//! `anchor` is stored in those same 96-dpi units, so a pinned tab keeps its
//! relative place when scaling changes; `cols` is a count.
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
use std::sync::{Mutex, OnceLock};

use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::{BOOL, COLORREF, LPARAM, POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO, MONITORINFOEXW,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::{
    SystemParametersInfoW, MONITORINFOF_PRIMARY, SPI_GETWORKAREA,
    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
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

/// Free tab position, stored in 96-dpi units as an offset from the work-area
/// top-left so that changes in monitor size, taskbar height or display scaling
/// keep the tab where it belongs.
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

    /// Corner radius for a tab of this size, in pixels, on a display of the
    /// given density.
    pub fn radius(&self, w: i32, h: i32, scale: Scale) -> i32 {
        match self.shape {
            Shape::Square => 0,
            Shape::Rounded => scale.px(10).min(w.min(h) / 2),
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
    /// Display this group lives on (`\\.\DISPLAY2`). Missing = primary, so a
    /// single-screen config never names a device.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub monitor: Option<String>,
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

// Every length below is authored for a 96-dpi display (100 % scaling) and is
// multiplied by the display's effective DPI at use time (`Scale::px`).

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

/// Accepted tab-label font sizes, in 96-dpi pixels.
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

/// Density of a display, relative to the 96-dpi layout above. Windows lets the
/// user pick 100 % .. 500 %; silly values from an odd driver are clamped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Scale {
    dpi: u32,
}

impl Scale {
    /// 100 % scaling: the numbers in this module are already pixels.
    pub const ONE: Scale = Scale { dpi: 96 };

    pub fn of_dpi(dpi: u32) -> Scale {
        Scale {
            dpi: dpi.clamp(72, 480),
        }
    }

    /// A 96-dpi length in physical pixels on this display.
    pub fn px(self, v: i32) -> i32 {
        ((v as f32 * self.dpi as f32) / 96.0).round() as i32
    }

    /// Physical pixels back to the 96-dpi length that produced them. Used for
    /// stored positions, which survive a scaling change.
    pub fn unpx(self, v: i32) -> i32 {
        ((v as f32 * 96.0) / self.dpi as f32).round() as i32
    }

    /// A 96-dpi floating-point length on this display.
    pub fn f(self, v: f32) -> f32 {
        v * self.dpi as f32 / 96.0
    }
}

impl Default for Scale {
    fn default() -> Self {
        Scale::ONE
    }
}

/// A display's usable rectangle plus its density: everything layout needs.
#[derive(Clone, Copy, Debug)]
pub struct Area {
    pub rect: RECT,
    pub scale: Scale,
}

impl Area {
    pub fn new(rect: RECT, scale: Scale) -> Area {
        Area { rect, scale }
    }

    /// Work area at 100 % scaling: the unit tests' display.
    #[cfg(test)]
    pub fn at96(rect: RECT) -> Area {
        Area::new(rect, Scale::ONE)
    }

    pub fn w(self) -> i32 {
        self.rect.right - self.rect.left
    }

    pub fn h(self) -> i32 {
        self.rect.bottom - self.rect.top
    }
}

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
        // Layout is monitor-relative, so the display list has to be current
        // before edge/slot normalisation and before the first tab is placed.
        refresh_monitors();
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
                monitor: None,
                opacity: None,
                color: None,
                cols: None,
                style: TabStyle::default(),
            });
        }

        // A display that is gone takes its groups back to the primary, and
        // every slot has to be unique per display and edge.
        let attached = monitors();
        let default = self.default_edge.unwrap_or(Edge::Right);
        let mut used: Vec<(Option<String>, Edge, usize)> = Vec::new();
        for g in self.groups.iter_mut() {
            if let Some(name) = &g.monitor {
                if !attached.iter().any(|m| &m.device == name) {
                    g.monitor = None;
                }
            }
            let e = g.edge.unwrap_or(default);
            g.edge = Some(e);
            let key = (g.monitor.clone(), e);
            let slot = match g.slot {
                Some(s) if !used.contains(&(key.0.clone(), e, s)) => s,
                _ => (0..)
                    .find(|s| !used.contains(&(key.0.clone(), e, *s)))
                    .unwrap_or(0),
            };
            g.slot = Some(slot);
            used.push((key.0, e, slot));
        }
        self.groups
            .sort_by_key(|g| (g.edge.unwrap_or(default) as u8, g.slot.unwrap_or(0)));
    }

    fn next_slot(&self, edge: Edge) -> usize {
        self.groups
            .iter()
            .filter(|g| g.monitor.is_none())
            .filter(|g| g.edge.unwrap_or(self.default_edge.unwrap_or(Edge::Right)) == edge)
            .filter_map(|g| g.slot)
            .max()
            .map(|m| m + 1)
            .unwrap_or(0)
    }
}

/// One display, as far as layout is concerned: where its usable area is (the
/// screen minus taskbar and other appbars) and how dense it is.
#[derive(Clone, Debug)]
pub struct Monitor {
    /// Device name (`\\.\DISPLAY2`), stable across reboots.
    pub device: String,
    pub work: RECT,
    pub dpi: u32,
    pub primary: bool,
}

impl Monitor {
    pub fn scale(&self) -> Scale {
        Scale::of_dpi(self.dpi)
    }

    /// What layout wants: the usable rectangle and the density together.
    pub fn area(&self) -> Area {
        Area::new(self.work, self.scale())
    }
}

/// Enumerated on demand and cached: layout asks for a work area on every show,
/// hover and drop step, but the display set only changes on `WM_DISPLAYCHANGE`.
static MONITORS: OnceLock<Mutex<Vec<Monitor>>> = OnceLock::new();

fn cache() -> std::sync::MutexGuard<'static, Vec<Monitor>> {
    MONITORS
        .get_or_init(|| Mutex::new(enumerate_monitors()))
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Re-read the displays: at startup and on `WM_DISPLAYCHANGE`.
pub fn refresh_monitors() {
    *cache() = enumerate_monitors();
}

fn enumerate_monitors() -> Vec<Monitor> {
    unsafe extern "system" fn each(hmon: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> BOOL {
        // SAFETY: `data` is the vector owned by `enumerate_monitors`, which
        // outlives the enumeration.
        let list = unsafe { &mut *(data.0 as *mut Vec<Monitor>) };
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
        if !unsafe { GetMonitorInfoW(hmon, &mut info.monitorInfo as *mut MONITORINFO) }.as_bool() {
            return BOOL(1);
        }
        let len = info
            .szDevice
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(info.szDevice.len());
        let (mut dx, mut dy) = (96u32, 96u32);
        let _ = unsafe { GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy) };
        list.push(Monitor {
            device: String::from_utf16_lossy(&info.szDevice[..len]),
            work: info.monitorInfo.rcWork,
            dpi: dx,
            primary: info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
        });
        BOOL(1)
    }

    let mut list: Vec<Monitor> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(
            HDC::default(),
            None,
            Some(each),
            LPARAM(&mut list as *mut Vec<Monitor> as isize),
        );
    }
    if list.is_empty() {
        list.push(system_monitor());
    }
    if !list.iter().any(|m| m.primary) {
        list[0].primary = true;
    }
    list
}

/// The old single-screen answer, used only if enumeration fails.
fn system_monitor() -> Monitor {
    let mut r = RECT::default();
    unsafe {
        let _ = SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some(&mut r as *mut RECT as *mut std::ffi::c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
    }
    Monitor {
        device: String::new(),
        work: r,
        dpi: 96,
        primary: true,
    }
}

/// Snapshot of the displays: logging, pickers and monitor bookkeeping.
pub fn monitors() -> Vec<Monitor> {
    cache().clone()
}

/// The display a group belongs to. `None` is the primary; an unknown name (a
/// monitor that was unplugged) also falls back to the primary.
pub fn monitor_named(name: Option<&str>) -> Monitor {
    let list = cache();
    name.and_then(|n| list.iter().find(|m| m.device == n))
        .or_else(|| list.iter().find(|m| m.primary))
        .or_else(|| list.first())
        .cloned()
        .unwrap_or_else(system_monitor)
}

/// Usable rectangle and DPI of the display a group belongs to.
pub fn area_named(name: Option<&str>) -> Area {
    monitor_named(name).area()
}

/// Display under a screen point; the nearest one when the point is between
/// displays.
pub fn monitor_at(pt: POINT) -> Monitor {
    let list = cache();
    list.iter()
        .find(|m| inside(m.work, pt))
        .or_else(|| list.iter().min_by_key(|m| distance_sq(m.work, pt)))
        .cloned()
        .unwrap_or_else(system_monitor)
}

/// Display holding most of `r`; the nearest one when it lies between displays.
/// This is how a dropped tab learns which monitor it landed on.
pub fn monitor_for_rect(r: RECT) -> Monitor {
    let mut picked: Option<Monitor> = None;
    let mut best = 0i64;
    {
        let list = cache();
        for m in list.iter() {
            let area = overlap(m.work, r);
            if area > best {
                best = area;
                picked = Some(m.clone());
            }
        }
    }
    picked.unwrap_or_else(|| {
        monitor_at(POINT {
            x: (r.left + r.right) / 2,
            y: (r.top + r.bottom) / 2,
        })
    })
}

/// The `monitor` value to store for a group on this display: `None` for the
/// primary, so the common single-screen config stays free of device names.
pub fn monitor_choice(m: &Monitor) -> Option<String> {
    if m.primary {
        None
    } else {
        Some(m.device.clone())
    }
}

fn inside(r: RECT, p: POINT) -> bool {
    p.x >= r.left && p.x < r.right && p.y >= r.top && p.y < r.bottom
}

fn overlap(a: RECT, b: RECT) -> i64 {
    let w = (a.right.min(b.right) - a.left.max(b.left)).max(0) as i64;
    let h = (a.bottom.min(b.bottom) - a.top.max(b.top)).max(0) as i64;
    w * h
}

fn distance_sq(r: RECT, p: POINT) -> i64 {
    let dx = (r.left - p.x).max(p.x - r.right).max(0) as i64;
    let dy = (r.top - p.y).max(p.y - r.bottom).max(0) as i64;
    dx * dx + dy * dy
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

/// Width and height of a tab handle in the given orientation, on a display
/// with the given density.
pub fn tab_size(scale: Scale, vertical: bool) -> (i32, i32) {
    let thick = scale.px(TAB_THICK);
    let long = scale.px(TAB_LONG);
    if vertical {
        (thick, long)
    } else {
        (long, thick)
    }
}

/// True when a free tab at `a.x` (96-dpi work-area offset) belongs against a
/// vertical edge. The zone is measured with the long side, so a horizontal tab
/// touching the edge counts as well.
pub fn free_is_vertical(area: Area, a: Anchor) -> bool {
    let snap = area.scale.px(EDGE_SNAP);
    let long = area.scale.px(TAB_LONG);
    let x = area.scale.px(a.x);
    x <= snap || x + long >= area.w() - snap
}

/// Screen rect of the tab handle for `slot` on `edge`, on the display whose
/// usable rectangle and density are `area`.
pub fn tab_rect(area: Area, edge: Edge, slot: usize) -> RECT {
    let wa = area.rect;
    let thick = area.scale.px(TAB_THICK);
    let long = area.scale.px(TAB_LONG);
    let gap = area.scale.px(TAB_GAP);
    let start = area.scale.px(TAB_START);
    let offset = start + slot as i32 * (long + gap);
    match edge {
        Edge::Right => RECT {
            left: wa.right - thick,
            top: wa.top + offset,
            right: wa.right,
            bottom: wa.top + offset + long,
        },
        Edge::Left => RECT {
            left: wa.left,
            top: wa.top + offset,
            right: wa.left + thick,
            bottom: wa.top + offset + long,
        },
        Edge::Bottom => RECT {
            left: wa.left + offset,
            top: wa.bottom - thick,
            right: wa.left + offset + long,
            bottom: wa.bottom,
        },
        Edge::Top => RECT {
            left: wa.left + offset,
            top: wa.top,
            right: wa.left + offset + long,
            bottom: wa.top + thick,
        },
    }
}

/// Screen rect of a freely anchored tab, clamped to the display's work area.
pub fn anchored_rect(area: Area, a: Anchor) -> RECT {
    let wa = area.rect;
    let (w, h) = tab_size(area.scale, free_is_vertical(area, a));
    let x = wa.left + area.scale.px(a.x);
    let y = wa.top + area.scale.px(a.y);
    let max_x = (wa.right - w).max(wa.left);
    let max_y = (wa.bottom - h).max(wa.top);
    let x = x.clamp(wa.left, max_x);
    let y = y.clamp(wa.top, max_y);
    RECT {
        left: x,
        top: y,
        right: x + w,
        bottom: y + h,
    }
}

/// Anchor for a tab dropped as screen rect `r` on the display `area`.
///
/// A drop against the left or right work-area edge snaps flush and becomes
/// vertical; anywhere else the tab stays horizontal where it was dropped.
/// Pure arithmetic on the final mouse position: nothing is polled.
pub fn drop_anchor(area: Area, r: RECT) -> Anchor {
    let width = area.w();
    let height = area.h();
    let snap = area.scale.px(EDGE_SNAP);
    let long = area.scale.px(TAB_LONG);
    let thick = area.scale.px(TAB_THICK);
    let mut x = r.left - area.rect.left;
    let y = r.top - area.rect.top;

    let vertical = x <= snap || x + long >= width - snap;
    if vertical {
        x = if x <= snap { 0 } else { width - thick };
    }

    let (w, h) = tab_size(area.scale, vertical);
    let max_x = (width - w).max(0);
    let max_y = (height - h).max(0);
    Anchor {
        x: area.scale.unpx(x.clamp(0, max_x)),
        y: area.scale.unpx(y.clamp(0, max_y)),
    }
}

/// Keep a rect inside the given work area, moving it as little as possible.
pub fn clamp_rect(area: Area, mut r: RECT) -> RECT {
    let wa = area.rect;
    let margin = area.scale.px(4);
    if r.right - r.left > area.w() {
        r.right = r.left + area.w();
    }
    if r.bottom - r.top > area.h() {
        r.bottom = r.top + area.h();
    }
    if r.left < wa.left + margin {
        let d = wa.left + margin - r.left;
        r.left += d;
        r.right += d;
    }
    if r.right > wa.right - margin {
        let d = r.right - (wa.right - margin);
        r.left -= d;
        r.right -= d;
    }
    if r.top < wa.top + margin {
        let d = wa.top + margin - r.top;
        r.top += d;
        r.bottom += d;
    }
    if r.bottom > wa.bottom - margin {
        let d = r.bottom - (wa.bottom - margin);
        r.top -= d;
        r.bottom -= d;
    }
    r
}

/// Widest grid that still fits the given work area.
pub fn max_cols(area: Area) -> i32 {
    let pad = area.scale.px(PANEL_PAD);
    let cell = area.scale.px(CELL_W).max(1);
    let usable = area.w() - pad * 2 - area.scale.px(16);
    (usable / cell).clamp(MIN_COLS, MAX_COLS)
}

pub fn clamp_cols(area: Area, cols: i32) -> i32 {
    cols.clamp(MIN_COLS, max_cols(area))
}

/// Column count that best matches a panel width, so a drag snaps to cells.
pub fn cols_for_width(area: Area, width: i32) -> i32 {
    let pad = area.scale.px(PANEL_PAD);
    let cell = area.scale.px(CELL_W).max(1);
    let cells = (width - pad * 2).max(0);
    clamp_cols(area, (cells + cell / 2) / cell)
}

pub fn panel_width(area: Area, cols: i32) -> i32 {
    clamp_cols(area, cols) * area.scale.px(CELL_W) + area.scale.px(PANEL_PAD) * 2
}

pub fn panel_size(area: Area, items: usize, cols: i32) -> (i32, i32) {
    let cols = clamp_cols(area, cols);
    let header = area.scale.px(PANEL_HEADER);
    let cell_h = area.scale.px(CELL_H);
    let pad = area.scale.px(PANEL_PAD);
    let rows = ((items.max(1) as i32) + cols - 1) / cols;
    let w = panel_width(area, cols);
    let h = (header + rows * cell_h + pad)
        .min(area.h() - area.scale.px(90))
        .max(header + cell_h + pad);
    (w, h)
}

/// Panel next to a free tab: it opens towards the side with more room.
pub fn panel_rect_free(area: Area, tab: RECT, size: (i32, i32)) -> RECT {
    let wa = area.rect;
    let (w, h) = size;
    let cx = (tab.left + tab.right) / 2;
    let cy = (tab.top + tab.bottom) / 2;
    let room_left = cx - wa.left;
    let room_right = wa.right - cx;
    let room_top = cy - wa.top;
    let room_bottom = wa.bottom - cy;
    let gap = area.scale.px(8);
    let drop = area.scale.px(24);

    let r = if room_left.max(room_right) >= w + area.scale.px(12) {
        let left = if room_left >= room_right {
            tab.left - w - gap
        } else {
            tab.right + gap
        };
        RECT {
            left,
            top: tab.top - drop,
            right: left + w,
            bottom: tab.top - drop + h,
        }
    } else {
        let top = if room_bottom >= room_top {
            tab.bottom + gap
        } else {
            tab.top - h - gap
        };
        let left = tab.left - (w - (tab.right - tab.left)) / 2;
        RECT {
            left,
            top,
            right: left + w,
            bottom: top + h,
        }
    };
    clamp_rect(area, r)
}

/// Panel sits next to its tab, clamped inside the display's work area.
pub fn panel_rect(area: Area, edge: Edge, tab: RECT, size: (i32, i32)) -> RECT {
    let (w, h) = size;
    let gap = area.scale.px(8);
    let drop = area.scale.px(24);
    let long = area.scale.px(TAB_LONG);
    let r = match edge {
        Edge::Right => RECT {
            left: tab.left - w - gap,
            top: tab.top - drop,
            right: tab.left - gap,
            bottom: tab.top - drop + h,
        },
        Edge::Left => RECT {
            left: tab.right + gap,
            top: tab.top - drop,
            right: tab.right + gap + w,
            bottom: tab.top - drop + h,
        },
        Edge::Bottom => RECT {
            left: tab.left - w / 2 + long / 2,
            top: tab.top - h - gap,
            right: tab.left - w / 2 + long / 2 + w,
            bottom: tab.top - gap,
        },
        Edge::Top => RECT {
            left: tab.left - w / 2 + long / 2,
            top: tab.bottom + gap,
            right: tab.left - w / 2 + long / 2 + w,
            bottom: tab.bottom + gap + h,
        },
    };
    clamp_rect(area, r)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The primary display's work area in the tests: 1920 x 1040, so a 40 px
    /// taskbar, at 100 % scaling.
    fn primary() -> Area {
        Area::at96(RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1040,
        })
    }

    /// A second display to the right, taller and with its own taskbar.
    fn secondary() -> Area {
        Area::at96(RECT {
            left: 1920,
            top: 0,
            right: 3840,
            bottom: 1080,
        })
    }

    fn px(v: i32) -> i32 {
        Scale::ONE.px(v)
    }

    #[test]
    fn docked_tabs_stack_on_their_own_display() {
        let a = tab_rect(primary(), Edge::Right, 0);
        assert_eq!(a.left, 1920 - px(TAB_THICK));
        assert_eq!(a.top, px(TAB_START));

        let b = tab_rect(primary(), Edge::Right, 1);
        assert_eq!(b.top, px(TAB_START) + px(TAB_LONG) + px(TAB_GAP));

        let c = tab_rect(secondary(), Edge::Right, 0);
        assert_eq!(c.left, 3840 - px(TAB_THICK));
        assert_eq!(c.top, px(TAB_START));
    }

    #[test]
    fn anchored_tabs_stay_inside_their_display() {
        let a = anchored_rect(secondary(), Anchor { x: 0, y: 0 });
        assert_eq!((a.left, a.top), (1920, 0));

        let b = anchored_rect(secondary(), Anchor { x: 9000, y: 9000 });
        assert_eq!(b.right, 3840);
        assert_eq!(b.bottom, 1080);
    }

    #[test]
    fn dropping_near_a_side_edge_snaps_flush() {
        let left = RECT {
            left: 20,
            top: 200,
            right: 20 + px(TAB_LONG),
            bottom: 200 + px(TAB_THICK),
        };
        assert_eq!(drop_anchor(primary(), left), Anchor { x: 0, y: 200 });

        let middle = RECT {
            left: 800,
            top: 300,
            right: 800 + px(TAB_LONG),
            bottom: 300 + px(TAB_THICK),
        };
        assert_eq!(drop_anchor(primary(), middle), Anchor { x: 800, y: 300 });

        // The same drop on the second display is measured from its corner.
        let second = RECT {
            left: 1930,
            top: 100,
            right: 1930 + px(TAB_LONG),
            bottom: 100 + px(TAB_THICK),
        };
        assert_eq!(drop_anchor(secondary(), second), Anchor { x: 0, y: 100 });
    }

    #[test]
    fn free_tabs_turn_vertical_only_against_side_edges() {
        assert!(free_is_vertical(primary(), Anchor { x: 0, y: 400 }));
        assert!(free_is_vertical(
            primary(),
            Anchor {
                x: 1920 - px(TAB_THICK),
                y: 400
            }
        ));
        assert!(!free_is_vertical(primary(), Anchor { x: 700, y: 400 }));
    }

    #[test]
    fn panels_are_clamped_to_the_work_area_they_open_on() {
        let tab = tab_rect(secondary(), Edge::Right, 0);
        let r = panel_rect(secondary(), Edge::Right, tab, (400, 500));
        assert!(r.left >= 1920);
        assert!(r.right <= 3840);
        assert!(r.top >= 0);
        assert!(r.bottom <= 1080);
    }

    #[test]
    fn layout_follows_the_display_dpi() {
        // 150 %: the same logical tab is 1.5x larger and starts 1.5x lower.
        let area = Area::new(primary().rect, Scale::of_dpi(144));
        let r = tab_rect(area, Edge::Right, 0);
        assert_eq!(r.right - r.left, 57); // 38 * 1.5
        assert_eq!(r.bottom - r.top, 174); // 116 * 1.5
        assert_eq!(r.top, 144); // 96 * 1.5
        assert_eq!(r.right, 1920);
        assert_eq!(panel_width(area, 4), 4 * 126 + 48); // cells and padding scale
        assert_eq!(max_cols(area), MAX_COLS); // 1920 px fits the full 12-column cap

        // Anchors are stored at 96 dpi too, so they land at the same relative
        // place and survive a change of scaling.
        let free = anchored_rect(area, Anchor { x: 800, y: 200 });
        assert_eq!((free.left, free.top), (1200, 300));
        assert_eq!((free.right - free.left, free.bottom - free.top), (174, 57));
        let dropped = RECT {
            left: 1200,
            top: 300,
            right: 1200 + 174,
            bottom: 300 + 57,
        };
        assert_eq!(drop_anchor(area, dropped), Anchor { x: 800, y: 200 });
    }
}
