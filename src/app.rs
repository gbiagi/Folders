//! Application state, shared by every tab and panel window.
//!
//! The UI is single threaded: all window procedures run on the thread that
//! created the message loop, so a thread-local `RefCell` is both safe and free.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, DestroyWindow, GetCursorPos, GetForegroundWindow,
    GetWindowRect, IsWindowVisible, PostMessageW, SetForegroundWindow, ShowWindow, TrackPopupMenu,
    HMENU, MENU_ITEM_FLAGS, MF_CHECKED, MF_GRAYED, MF_SEPARATOR, MF_STRING, SW_HIDE, TPM_LEFTALIGN,
    TPM_NONOTIFY, TPM_RETURNCMD, TPM_TOPALIGN,
};

use crate::config::{self, Anchor, Config, Edge};
use crate::groups::{self, Item};
use crate::{desktop, drop, icons, panel, render, shell, tab};

pub struct Group {
    pub name: String,
    pub dir: PathBuf,
    pub edge: Edge,
    pub slot: usize,
    /// Free position; `None` means docked to `edge` at `slot`.
    pub anchor: Option<Anchor>,
    /// Display the group lives on; `None` is the primary.
    pub monitor: Option<String>,
    /// Opacity of the collapsed tab, in percent.
    pub opacity: u8,
    /// Explicit tab accent; `None` means the slot palette decides.
    pub color: Option<COLORREF>,
    /// Shape, font, size and alignment of the tab handle.
    pub style: config::TabStyle,
    /// Icons per row in the open panel.
    pub cols: i32,
    pub tab: HWND,
    pub panel: HWND,
    pub items: Vec<Item>,
    pub loaded: bool,
    pub stamp: Option<std::time::SystemTime>,
}

impl Group {
    /// The display this group belongs to.
    pub fn display(&self) -> config::Monitor {
        config::monitor_named(self.monitor.as_deref())
    }

    /// Usable rectangle and density of that display.
    pub fn area(&self) -> config::Area {
        self.display().area()
    }

    /// Shorthand for every painter and hit test that sizes itself.
    pub fn scale(&self) -> config::Scale {
        self.display().scale()
    }

    pub fn tab_rect(&self) -> RECT {
        let area = self.area();
        match self.anchor {
            Some(a) => config::anchored_rect(area, a),
            None => config::tab_rect(area, self.edge, self.slot),
        }
    }

    /// Docked tabs follow their edge; free tabs are horizontal unless they sit
    /// against the left or right screen edge.
    pub fn vertical(&self) -> bool {
        let area = self.area();
        match self.anchor {
            Some(a) => config::free_is_vertical(area, a),
            None => config::is_vertical(self.edge),
        }
    }

    pub fn accent(&self) -> COLORREF {
        self.color.unwrap_or_else(|| render::accent(self.slot))
    }

    /// Layered-window alpha for the collapsed state.
    pub fn alpha(&self) -> u8 {
        let pct = self.opacity.clamp(config::MIN_OPACITY, config::MAX_OPACITY) as u16;
        (pct * 255 / 100) as u8
    }
}

/// An in-progress tab drag (moving a group to a free position).
pub struct Drag {
    pub idx: usize,
    pub start: POINT,
    pub grab: POINT,
    pub moved: bool,
}

/// An in-progress panel width drag. The grid grows from a fixed reference, so
/// the edge under the cursor stays put while the column count snaps.
pub struct PanelResize {
    pub idx: usize,
    /// Screen x of the edge, or of the centre for panels that grow both ways.
    pub origin: i32,
    /// `+1` grows to the right of `origin`, `-1` to the left; unused when centred.
    pub dir: i32,
    pub centered: bool,
    pub start_cols: i32,
}

#[allow(dead_code)] // cfg is kept for later write-back of group edits
pub struct App {
    pub cfg: Config,
    pub groups: Vec<Group>,
    pub icons: HashMap<PathBuf, isize>,
    pub open: Option<usize>,
    pub hover: Option<(usize, usize)>,
    pub hover_tab: Option<usize>,
    /// Group whose tab a desktop icon is currently being dragged over.
    pub drop_hot: Option<usize>,
    pub host: HWND,
    /// Hidden window that owns the hotkeys and the popup menus.
    pub main: HWND,
    pub drag: Option<Drag>,
    pub resize: Option<PanelResize>,
    /// Panel whose resize grip the cursor is on, for the hint colour.
    pub grip_hot: Option<usize>,
    /// Panel whose header folder button is under the cursor.
    pub folder_hot: Option<usize>,
    /// An item menu is up: the panel must not auto-hide underneath it.
    pub menu_open: bool,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

pub fn init(app: App) {
    APP.with(|cell| *cell.borrow_mut() = Some(app));
}

pub fn with<R>(f: impl FnOnce(&mut App) -> R) -> R {
    APP.with(|cell| {
        let mut b = cell.borrow_mut();
        f(b.as_mut().expect("app not initialised"))
    })
}

/// Non-panicking variant for window procedures: a message that arrives while
/// the state is already borrowed is simply left to DefWindowProc.
pub fn try_with<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|cell| match cell.try_borrow_mut() {
        Ok(mut b) => b.as_mut().map(f),
        Err(_) => None,
    })
}

impl App {
    pub fn new(cfg: Config) -> App {
        let mut groups = Vec::new();
        for g in &cfg.groups {
            let dir = cfg.root_path().join(&g.folder);
            let area = config::area_named(g.monitor.as_deref());
            groups.push(Group {
                name: g.folder.clone(),
                dir,
                edge: g.edge.unwrap_or(Edge::Right),
                slot: g.slot.unwrap_or(0),
                anchor: g.anchor,
                monitor: g.monitor.clone(),
                opacity: g
                    .opacity
                    .unwrap_or(config::DEFAULT_OPACITY)
                    .clamp(config::MIN_OPACITY, config::MAX_OPACITY),
                color: g.color.as_deref().and_then(config::parse_hex),
                style: g.style.clone().normalized(),
                cols: config::clamp_cols(area, g.cols.unwrap_or(config::DEFAULT_COLS)),
                tab: HWND::default(),
                panel: HWND::default(),
                items: Vec::new(),
                loaded: false,
                stamp: None,
            });
        }
        App {
            cfg,
            groups,
            icons: HashMap::new(),
            open: None,
            hover: None,
            hover_tab: None,
            drop_hot: None,
            host: HWND::default(),
            main: HWND::default(),
            drag: None,
            resize: None,
            grip_hot: None,
            folder_hot: None,
            menu_open: false,
        }
    }

    pub fn refresh(&mut self, idx: usize) {
        let scanned = groups::scan(&self.groups[idx].dir);
        let mut items = scanned.items;
        for it in items.iter_mut() {
            it.icon = match self.icons.get(&it.path) {
                Some(h) => *h,
                None => {
                    let h = icons::for_path(&it.path);
                    if h != 0 {
                        self.icons.insert(it.path.clone(), h);
                    }
                    h
                }
            };
        }
        self.groups[idx].items = items;
        self.groups[idx].stamp = scanned.stamp;
        self.groups[idx].loaded = true;
    }

    pub fn is_open(&self, idx: usize) -> bool {
        self.open == Some(idx) && desktop::alive(self.groups[idx].panel)
    }

    pub fn show(&mut self, idx: usize) {
        if idx >= self.groups.len() {
            return;
        }
        if self.is_open(idx) && unsafe { IsWindowVisible(self.groups[idx].panel).as_bool() } {
            return;
        }

        // only one panel at a time
        if let Some(prev) = self.open {
            if prev != idx {
                self.hide(prev);
            }
        }

        if !desktop::alive(self.groups[idx].tab) {
            if let Some(h) = tab::create(self, idx) {
                self.groups[idx].tab = h;
            }
        }

        if !desktop::alive(self.groups[idx].panel) {
            match panel::create(self, idx) {
                Some(h) => self.groups[idx].panel = h,
                None => return,
            }
        }

        let stale = !self.groups[idx].loaded || {
            let dir = self.groups[idx].dir.clone();
            std::fs::metadata(&dir).and_then(|m| m.modified()).ok() != self.groups[idx].stamp
        };
        if stale {
            self.refresh(idx);
        }

        let h = self.groups[idx].panel;
        unsafe {
            let _ = ShowWindow(
                h,
                windows::Win32::UI::WindowsAndMessaging::SW_SHOWNOACTIVATE,
            );
        }
        // Place after showing: SetWindowPos(HWND_TOP) on a hidden child does not
        // guarantee the z-order it gets when it becomes visible.
        self.place_panel(idx);
        self.open = Some(idx);
        self.hover = None;
        crate::log!("open  {idx} {}", self.groups[idx].name);
    }

    /// Standard rect for this group's panel at a given column count.
    fn panel_target(&self, idx: usize, cols: i32) -> RECT {
        let g = &self.groups[idx];
        let area = g.area();
        let tab = g.tab_rect();
        let size = config::panel_size(area, g.items.len(), cols);
        if g.anchor.is_some() {
            config::panel_rect_free(area, tab, size)
        } else {
            config::panel_rect(area, g.edge, tab, size)
        }
    }

    /// Size and position an existing panel for the current item count and
    /// column choice. The panel may already be visible (a drop added items, a
    /// resize changed the grid), so placing it is enough; `show` reveals it
    /// first.
    fn place_panel(&mut self, idx: usize) {
        if idx >= self.groups.len() {
            return;
        }
        let h = self.groups[idx].panel;
        if !desktop::alive(h) {
            return;
        }
        let rect = self.panel_target(idx, self.groups[idx].cols);
        let radius = self.groups[idx].scale().px(16);
        desktop::place(h, rect, radius);
        unsafe {
            let _ = windows::Win32::Graphics::Gdi::InvalidateRect(h, None, false);
        }
        if std::env::var("FOLDERS_DEBUG").is_ok() {
            crate::log!("panel {h:?} rect={:?} visible={}", window_rect(h), unsafe {
                IsWindowVisible(h).as_bool()
            });
        }
    }

    pub fn hide(&mut self, idx: usize) {
        if idx >= self.groups.len() {
            return;
        }
        let h = self.groups[idx].panel;
        if desktop::alive(h) {
            unsafe {
                let _ = ShowWindow(h, SW_HIDE);
            }
        }
        if self.open == Some(idx) {
            self.open = None;
            crate::log!("close {idx} {}", self.groups[idx].name);
        }
        if self.hover.map(|(g, _)| g) == Some(idx) {
            self.hover = None;
        }
        if self.grip_hot == Some(idx) {
            self.grip_hot = None;
        }
        if self.folder_hot == Some(idx) {
            self.folder_hot = None;
        }
        if self.resize.as_ref().map(|r| r.idx) == Some(idx) {
            let start = self.resize.take().map(|r| r.start_cols);
            if start.is_some_and(|c| c != self.groups[idx].cols) {
                self.save();
            }
        }
    }

    pub fn hide_all(&mut self) {
        let ids: Vec<usize> = (0..self.groups.len()).collect();
        for i in ids {
            self.hide(i);
        }
    }

    /// Re-read the displays and put everything back where it belongs. Called
    /// when monitors or the taskbar change, without polling.
    pub fn reflow(&mut self) {
        config::refresh_monitors();
        if self.settle_monitors() {
            self.save();
        }
        for i in 0..self.groups.len() {
            tab::reposition(self, i);
        }
        if let Some(i) = self.open {
            self.place_panel(i);
        }
        crate::log!(
            "layout reflowed for {} display(s)",
            config::monitors().len()
        );
    }

    /// Point groups whose display disappeared back at the primary and give
    /// every docked group a unique slot on its own display. Returns whether the
    /// layout had to change.
    fn settle_monitors(&mut self) -> bool {
        let attached = config::monitors();
        let mut changed = false;
        for g in self.groups.iter_mut() {
            if let Some(name) = &g.monitor {
                if !attached.iter().any(|m| &m.device == name) {
                    crate::log!(
                        "group {}: display {name} is gone, using the primary",
                        g.name
                    );
                    g.monitor = None;
                    changed = true;
                }
            }
        }
        let mut used: Vec<(Option<String>, Edge, usize)> = Vec::new();
        for g in self.groups.iter_mut() {
            if g.anchor.is_some() {
                continue;
            }
            let key = (g.monitor.clone(), g.edge);
            if used.contains(&(key.0.clone(), key.1, g.slot)) {
                g.slot = (0..)
                    .find(|s| !used.contains(&(key.0.clone(), key.1, *s)))
                    .unwrap_or(0);
                changed = true;
            }
            used.push((key.0, key.1, g.slot));
        }
        changed
    }

    /// Destroy and recreate every tab (and close the open panel). Window user
    /// data and the OLE drop targets all hold a group index, so removing a
    /// group rebuilds them instead of renumbering in place.
    pub fn rebuild(&mut self) {
        for g in self.groups.iter_mut() {
            if desktop::alive(g.tab) {
                unsafe {
                    let _ = DestroyWindow(g.tab);
                }
            }
            if desktop::alive(g.panel) {
                unsafe {
                    let _ = DestroyWindow(g.panel);
                }
            }
            g.tab = HWND::default();
            g.panel = HWND::default();
        }
        self.open = None;
        self.hover = None;
        self.hover_tab = None;
        self.drop_hot = None;
        self.drag = None;
        self.resize = None;
        self.grip_hot = None;
        self.folder_hot = None;
        self.menu_open = false;
        for i in 0..self.groups.len() {
            if let Some(h) = tab::create(self, i) {
                self.groups[i].tab = h;
            }
        }
    }

    pub fn toggle(&mut self, idx: usize) {
        if idx >= self.groups.len() {
            return;
        }
        if self.is_open(idx) && unsafe { IsWindowVisible(self.groups[idx].panel).as_bool() } {
            self.hide(idx);
        } else {
            self.show(idx);
        }
    }

    /// Arm the "mouse left" grace timer on this group's panel. Never while a
    /// resize drag owns the capture or an item menu is up: the panel must stay
    /// put.
    pub fn arm_hide(&self, idx: usize) {
        if self.resize.is_some() || self.menu_open {
            return;
        }
        let h = self.groups[idx].panel;
        if desktop::alive(h) {
            unsafe {
                windows::Win32::UI::WindowsAndMessaging::SetTimer(h, 2, 300, None);
            }
        }
    }

    pub fn cancel_hide(&self, idx: usize) {
        let h = self.groups[idx].panel;
        if desktop::alive(h) {
            unsafe {
                let _ = windows::Win32::UI::WindowsAndMessaging::KillTimer(h, 2);
            }
        }
    }

    pub fn maybe_hide(&mut self, idx: usize) {
        if self.resize.is_some() || self.menu_open {
            return;
        }
        let h = self.groups[idx].panel;
        if !desktop::alive(h) {
            return;
        }
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::KillTimer(h, 2);
        }

        let mut pt = POINT::default();
        unsafe {
            let _ = GetCursorPos(&mut pt);
        }
        let tabr = self.groups[idx].tab_rect();
        if std::env::var("FOLDERS_DEBUG").is_ok() {
            crate::log!(
                "maybe_hide {idx} cursor={},{} tab={:?} panel={:?}",
                pt.x,
                pt.y,
                tabr,
                window_rect(h)
            );
        }
        let over_tab = point_in(tabr, pt);
        // The grip runs along the panel's outer edge, so a release snaps the
        // edge exactly onto the cursor. Accept that border as "inside".
        let margin = self.groups[idx].scale().px(config::PANEL_GRIP);
        let mut pr = window_rect(h);
        pr.left -= margin;
        pr.top -= margin;
        pr.right += margin;
        pr.bottom += margin;
        let over_panel = point_in(pr, pt);
        if !over_tab && !over_panel {
            self.hide(idx);
        }
    }

    /// Item under a point in panel client coordinates.
    pub fn item_at(&self, idx: usize, x: i32, y: i32) -> Option<usize> {
        let g = self.groups.get(idx)?;
        let s = g.scale();
        let (pad, header, cell_w, cell_h) = (
            s.px(config::PANEL_PAD),
            s.px(config::PANEL_HEADER),
            s.px(config::CELL_W).max(1),
            s.px(config::CELL_H).max(1),
        );
        let cols = config::clamp_cols(g.area(), g.cols).max(1);
        if y < header || x < pad {
            return None;
        }
        let col = (x - pad) / cell_w;
        let row = (y - header) / cell_h;
        if col < 0 || col >= cols || row < 0 {
            return None;
        }
        let i = (row * cols + col) as usize;
        if i < g.items.len() {
            Some(i)
        } else {
            None
        }
    }

    pub fn launch(&mut self, idx: usize, item: usize) {
        if let Some(it) = self.groups[idx].items.get(item) {
            let path = it.path.clone();
            if !shell::launch(&path) {
                crate::log!("could not launch {}", path.display());
            }
        }
        self.hide(idx);
    }

    // ---- resizing the panel grid -------------------------------------

    /// Which vertical edges of the open panel can be dragged. Top and bottom
    /// panels grow from their centre, so both edges work; side panels grow away
    /// from the tab, so only the outer edge moves.
    pub fn grip_edges(&self, idx: usize) -> (bool, bool) {
        let g = match self.groups.get(idx) {
            Some(g) => g,
            None => return (false, false),
        };
        let r = window_rect(g.panel);
        if r.right <= r.left {
            return (false, false);
        }
        let pc = (r.left + r.right) / 2;
        let t = g.tab_rect();
        let tc = (t.left + t.right) / 2;
        let near = g.scale().px(24);
        if pc < tc - near {
            (true, false)
        } else if pc > tc + 24 {
            (false, true)
        } else {
            (true, true)
        }
    }

    /// Is the cursor on a resize grip? `x`/`y` are screen coordinates.
    pub fn grip_at(&self, idx: usize, x: i32, y: i32) -> bool {
        let g = match self.groups.get(idx) {
            Some(g) => g,
            None => return false,
        };
        let r = window_rect(g.panel);
        if r.right <= r.left {
            return false;
        }
        let s = g.scale();
        // The window is rounded, so the corners are not part of the grip.
        let corner = s.px(14);
        if y < r.top + corner || y > r.bottom - corner {
            return false;
        }
        let grip = s.px(config::PANEL_GRIP);
        let (left, right) = self.grip_edges(idx);
        (left && x <= r.left + grip) || (right && x >= r.right - grip)
    }

    /// Start dragging a panel edge. Returns false when `x` is not on a grip.
    pub fn resize_begin(&mut self, idx: usize, x: i32) -> bool {
        if idx >= self.groups.len() || !self.is_open(idx) {
            return false;
        }
        let r = window_rect(self.groups[idx].panel);
        if r.right <= r.left {
            return false;
        }
        let (left, right) = self.grip_edges(idx);
        let center = (r.left + r.right) / 2;
        let grip = self.groups[idx].scale().px(config::PANEL_GRIP);
        let (origin, dir, centered) = if left && x <= r.left + grip {
            if right {
                (center, 0, true)
            } else {
                (r.right, -1, false)
            }
        } else if right && x >= r.right - grip {
            if left {
                (center, 0, true)
            } else {
                (r.left, 1, false)
            }
        } else {
            return false;
        };

        self.cancel_hide(idx);
        self.hover = None;
        self.grip_hot = Some(idx);
        unsafe {
            let _ =
                windows::Win32::Graphics::Gdi::InvalidateRect(self.groups[idx].panel, None, false);
        }
        self.resize = Some(PanelResize {
            idx,
            origin,
            dir,
            centered,
            start_cols: self.groups[idx].cols,
        });
        true
    }

    /// Follow the cursor: snap the column count and re-place the panel so the
    /// grabbed edge stays under the pointer.
    pub fn resize_move(&mut self) {
        let (idx, origin, dir, centered) = match &self.resize {
            Some(r) => (r.idx, r.origin, r.dir, r.centered),
            None => return,
        };
        let mut pt = POINT::default();
        unsafe {
            let _ = GetCursorPos(&mut pt);
        }
        let dist = (pt.x - origin).abs();
        let area = self.groups[idx].area();
        let cols = config::cols_for_width(area, if centered { dist * 2 } else { dist });
        if cols == self.groups[idx].cols {
            return;
        }
        self.groups[idx].cols = cols;

        let mut r = self.panel_target(idx, cols);
        let w = r.right - r.left;
        if centered {
            r.left = origin - w / 2;
            r.right = r.left + w;
        } else if dir < 0 {
            r.right = origin;
            r.left = origin - w;
        } else {
            r.left = origin;
            r.right = origin + w;
        }
        let r = config::clamp_rect(area, r);
        let radius = self.groups[idx].scale().px(16);
        desktop::place(self.groups[idx].panel, r, radius);
        unsafe {
            let _ =
                windows::Win32::Graphics::Gdi::InvalidateRect(self.groups[idx].panel, None, false);
        }
    }

    /// Finish a resize; true when the column count changed (and was saved).
    pub fn resize_end(&mut self) -> bool {
        let r = match self.resize.take() {
            Some(r) => r,
            None => return false,
        };
        let changed = self.groups[r.idx].cols != r.start_cols;
        // The drag keeps the grabbed edge fixed; the normal placement is the
        // one to persist, so re-apply it now.
        self.place_panel(r.idx);
        if changed {
            let name = self.groups[r.idx].name.clone();
            let cols = self.groups[r.idx].cols;
            crate::log!("group {name}: {cols} columns");
            self.save();
        }
        changed
    }

    /// Capture was taken away before the button came up: restore the old grid.
    pub fn resize_cancel(&mut self) {
        let r = match self.resize.take() {
            Some(r) => r,
            None => return,
        };
        self.grip_hot = None;
        self.hover = None;
        if r.start_cols != self.groups[r.idx].cols {
            self.groups[r.idx].cols = r.start_cols;
            self.place_panel(r.idx);
        } else if desktop::alive(self.groups[r.idx].panel) {
            unsafe {
                let _ = windows::Win32::Graphics::Gdi::InvalidateRect(
                    self.groups[r.idx].panel,
                    None,
                    false,
                );
            }
        }
    }

    // ---- dropping files on a tab ------------------------------------

    /// Highlight the tab under an OLE drag and show its panel, so the target
    /// is obvious before the button is released. `None` clears the highlight.
    pub fn set_drop_hot(&mut self, idx: Option<usize>) {
        if self.drop_hot == idx {
            return;
        }
        let prev = self.drop_hot;
        self.drop_hot = idx;

        if let Some(i) = prev.filter(|&i| i < self.groups.len()) {
            unsafe {
                let _ =
                    windows::Win32::Graphics::Gdi::InvalidateRect(self.groups[i].tab, None, false);
            }
            if Some(i) != idx {
                self.arm_hide(i);
            }
        }
        if let Some(i) = idx {
            if i < self.groups.len() {
                // A drag never sends WM_MOUSEMOVE to the tab, so the panel has
                // to be opened here and a stale hide timer disarmed.
                self.cancel_hide(i);
                self.show(i);
                unsafe {
                    let _ = windows::Win32::Graphics::Gdi::InvalidateRect(
                        self.groups[i].tab,
                        None,
                        false,
                    );
                }
            }
        }
    }

    /// Files dropped on a tab: move them into the group's folder and refresh
    /// the panel. Returns how many items landed.
    pub fn accept_drop(&mut self, idx: usize, paths: Vec<PathBuf>) -> usize {
        if idx >= self.groups.len() {
            return 0;
        }
        let dir = self.groups[idx].dir.clone();
        let name = self.groups[idx].name.clone();
        let moved = drop::move_paths(&dir, &paths);
        if moved > 0 {
            self.refresh(idx);
            if self.open == Some(idx) && desktop::alive(self.groups[idx].panel) {
                self.place_panel(idx);
            }
            crate::log!("drop: {moved} item(s) into {name}");
        }
        moved
    }

    /// Clear the drop highlight only if this group owns it: `DragLeave` from
    /// the tab the pointer just left must not undo the next tab's `DragEnter`.
    pub fn clear_drop_hot(&mut self, idx: usize) {
        if self.drop_hot == Some(idx) {
            self.set_drop_hot(None);
        }
    }

    // ---- group management -------------------------------------------

    /// Write the in-memory groups back to `config.json`.
    fn save(&mut self) {
        self.cfg.groups = self
            .groups
            .iter()
            .map(|g| config::GroupCfg {
                folder: g.name.clone(),
                edge: Some(g.edge),
                slot: Some(g.slot),
                anchor: g.anchor,
                monitor: g.monitor.clone(),
                opacity: (g.opacity != config::DEFAULT_OPACITY).then_some(g.opacity),
                color: g.color.map(config::hex_of),
                cols: (g.cols != config::DEFAULT_COLS).then_some(g.cols),
                style: g.style.clone(),
            })
            .collect();
        self.cfg.save();
    }

    /// Next free slot on this display and edge.
    fn next_slot(&self, monitor: Option<&str>, edge: Edge) -> usize {
        self.groups
            .iter()
            .filter(|g| g.monitor.as_deref() == monitor && g.edge == edge)
            .map(|g| g.slot)
            .max()
            .map(|m| m + 1)
            .unwrap_or(0)
    }

    /// Create `<root>\<name>` on disk plus a tab for it.
    pub fn create_group(&mut self, name: &str) -> Result<usize, String> {
        let name = name.trim();
        validate_name(name)?;
        let dir = self.cfg.root_path().join(name);
        if dir.exists() {
            return Err("A folder with that name already exists".to_string());
        }
        if let Err(e) = std::fs::create_dir_all(&dir) {
            return Err(format!("Could not create the folder: {e}"));
        }

        let edge = self.cfg.default_edge.unwrap_or(Edge::Right);
        // New groups join the primary display's stack, like a fresh config.
        let slot = self.next_slot(None, edge);
        self.groups.push(Group {
            name: name.to_string(),
            dir,
            edge,
            slot,
            anchor: None,
            monitor: None,
            opacity: config::DEFAULT_OPACITY,
            color: None,
            style: config::TabStyle::default(),
            cols: config::DEFAULT_COLS,
            tab: HWND::default(),
            panel: HWND::default(),
            items: Vec::new(),
            loaded: false,
            stamp: None,
        });
        let idx = self.groups.len() - 1;
        if let Some(h) = tab::create(self, idx) {
            self.groups[idx].tab = h;
        }
        self.save();
        crate::log!("group created: {name}");
        Ok(idx)
    }

    /// Send the group's folder to the Recycle Bin and drop its tab. The folder
    /// goes first: when the shell refuses, nothing changes and the caller can
    /// show the message.
    pub fn delete_group(&mut self, idx: usize) -> Result<(), String> {
        let g = match self.groups.get(idx) {
            Some(g) => g,
            None => return Err("Group not found".to_string()),
        };
        let dir = g.dir.clone();
        let name = g.name.clone();

        // Only a direct child of the groups root may be removed. Names are
        // validated, but this also guards a hand-edited or odd config.
        let root = self.cfg.root_path();
        if dir.parent() != Some(root.as_path()) {
            return Err(format!(
                "{} is not directly inside the groups folder, so Folders will not delete it.",
                dir.display()
            ));
        }
        // A folder removed outside the app has nothing left to recycle; the tab
        // can still go.
        if dir.is_dir() {
            shell::recycle(&dir)?;
        }

        self.hide(idx);
        let gone = self.groups.remove(idx);
        unsafe {
            if desktop::alive(gone.tab) {
                let _ = DestroyWindow(gone.tab);
            }
            if desktop::alive(gone.panel) {
                let _ = DestroyWindow(gone.panel);
            }
        }
        self.rebuild();
        self.save();
        crate::log!("group deleted: {name} ({})", dir.display());
        Ok(())
    }

    /// Apply the editor: rename the folder when the name changed, plus the
    /// tab style, collapsed-opacity and accent-colour settings.
    pub fn edit_group(
        &mut self,
        idx: usize,
        name: &str,
        opacity: u8,
        color: Option<COLORREF>,
        style: config::TabStyle,
    ) -> Result<(), String> {
        if idx >= self.groups.len() {
            return Err("Group not found".to_string());
        }
        let name = name.trim();
        validate_name(name)?;

        if name != self.groups[idx].name {
            let dir = self.cfg.root_path().join(name);
            if dir.exists() {
                return Err("A folder with that name already exists".to_string());
            }
            let old = self.groups[idx].dir.clone();
            if let Err(e) = std::fs::rename(&old, &dir) {
                return Err(format!("Could not rename the folder: {e}"));
            }
            self.groups[idx].name = name.to_string();
            self.groups[idx].dir = dir;
            self.groups[idx].loaded = false;
            crate::log!("group renamed: {} -> {name}", old.display());
        }

        self.groups[idx].opacity = opacity.clamp(config::MIN_OPACITY, config::MAX_OPACITY);
        self.groups[idx].color = color;
        self.groups[idx].style = style.normalized();
        tab::restyle(self, idx);
        self.save();
        crate::log!(
            "group {}: opacity {}%, colour {}, {:?} {}{} {}px {:?}",
            self.groups[idx].name,
            self.groups[idx].opacity,
            color
                .map(config::hex_of)
                .unwrap_or_else(|| "auto".to_string()),
            self.groups[idx].style.shape,
            self.groups[idx].style.font,
            if self.groups[idx].style.bold {
                " bold"
            } else {
                ""
            },
            self.groups[idx].style.size,
            self.groups[idx].style.align,
        );
        Ok(())
    }

    pub fn autostart(&self) -> bool {
        self.cfg.autostart
    }

    /// Toggle "start with Windows" from the tray menu.
    pub fn set_autostart(&mut self, on: bool) {
        self.cfg.autostart = on;
        self.cfg.save();
        crate::startup::apply(on);
        crate::log!("autostart: {}", if on { "enabled" } else { "disabled" });
    }

    /// Swap this group's slot with its neighbour on the same edge.
    pub fn move_group(&mut self, idx: usize, delta: i32) {
        if idx >= self.groups.len() {
            return;
        }
        let edge = self.groups[idx].edge;
        let monitor = self.groups[idx].monitor.clone();
        let mut same: Vec<usize> = (0..self.groups.len())
            .filter(|&i| self.groups[i].edge == edge && self.groups[i].monitor == monitor)
            .collect();
        same.sort_by_key(|&i| self.groups[i].slot);
        let pos = match same.iter().position(|&i| i == idx) {
            Some(p) => p as i32,
            None => return,
        };
        let other_pos = pos + delta;
        if other_pos < 0 || other_pos as usize >= same.len() {
            return;
        }
        let other = same[other_pos as usize];

        self.hide(idx);
        self.hide(other);
        let slot = self.groups[idx].slot;
        self.groups[idx].slot = self.groups[other].slot;
        self.groups[other].slot = slot;
        tab::reposition(self, idx);
        tab::reposition(self, other);
        self.save();
        crate::log!("group {} moved {delta:+}", self.groups[idx].name);
    }

    /// Put a group back on an edge, clearing its free position. It stays on the
    /// display it was on.
    pub fn dock(&mut self, idx: usize, edge: Edge) {
        if idx >= self.groups.len() {
            return;
        }
        self.hide(idx);
        let monitor = self.groups[idx].monitor.clone();
        self.groups[idx].edge = edge;
        self.groups[idx].anchor = None;
        self.groups[idx].slot = self.next_slot(monitor.as_deref(), edge);
        tab::reposition(self, idx);
        unsafe {
            let _ =
                windows::Win32::Graphics::Gdi::InvalidateRect(self.groups[idx].tab, None, false);
        }
        self.save();
        crate::log!("group {} docked to {edge:?}", self.groups[idx].name);
    }

    /// Move a group to a free position: work-area offset plus the display the
    /// offset is measured from.
    pub fn place_free(&mut self, idx: usize, anchor: Anchor, monitor: Option<String>) {
        if idx >= self.groups.len() {
            return;
        }
        self.groups[idx].anchor = Some(anchor);
        self.groups[idx].monitor = monitor;
        unsafe {
            let _ =
                windows::Win32::Graphics::Gdi::InvalidateRect(self.groups[idx].tab, None, false);
        }
        tab::reposition(self, idx);
        self.save();
    }

    // ---- tab dragging -----------------------------------------------

    pub fn drag_begin(&mut self, idx: usize) {
        if idx >= self.groups.len() {
            return;
        }
        let mut pt = POINT::default();
        unsafe {
            let _ = GetCursorPos(&mut pt);
        }
        let r = self.groups[idx].tab_rect();
        self.drag = Some(Drag {
            idx,
            start: pt,
            grab: POINT {
                x: pt.x - r.left,
                y: pt.y - r.top,
            },
            moved: false,
        });
    }

    pub fn drag_move(&mut self) {
        let (idx, grab, start, was_moved) = match &self.drag {
            Some(d) => (d.idx, d.grab, d.start, d.moved),
            None => return,
        };
        let mut pt = POINT::default();
        unsafe {
            let _ = GetCursorPos(&mut pt);
        }
        let moved = was_moved || (pt.x - start.x).abs() + (pt.y - start.y).abs() > 3;
        if moved && !was_moved {
            self.hide(idx);
            self.hover_tab = None;
        }
        if let Some(d) = self.drag.as_mut() {
            d.moved = moved;
        }
        if !moved {
            return;
        }
        let (w, h) = config::tab_size(self.groups[idx].scale(), self.groups[idx].vertical());
        let rect = RECT {
            left: pt.x - grab.x,
            top: pt.y - grab.y,
            right: pt.x - grab.x + w,
            bottom: pt.y - grab.y + h,
        };
        desktop::place(self.groups[idx].tab, rect, 0);
        tab::apply_shape(
            self.groups[idx].tab,
            &self.groups[idx].style,
            self.groups[idx].scale(),
        );
    }

    /// Finish a drag; true when the tab actually moved.
    pub fn drag_end(&mut self) -> bool {
        let d = match self.drag.take() {
            Some(d) => d,
            None => return false,
        };
        if !d.moved {
            return false;
        }
        let r = window_rect(self.groups[d.idx].tab);
        let mon = config::monitor_for_rect(r);
        let area = mon.area();
        let a = config::drop_anchor(area, r);
        let name = self.groups[d.idx].name.clone();
        let vertical = config::free_is_vertical(area, a);
        self.place_free(d.idx, a, config::monitor_choice(&mon));
        crate::log!(
            "group {name} free at {},{}{} on {}",
            a.x,
            a.y,
            if vertical { " (vertical)" } else { "" },
            if mon.primary {
                "primary"
            } else {
                mon.device.as_str()
            }
        );
        true
    }

    pub fn drag_cancel(&mut self) {
        if let Some(d) = self.drag.take() {
            tab::reposition(self, d.idx);
        }
    }

    // ---- context menu -----------------------------------------------

    pub fn menu_state(&self, idx: usize) -> Option<MenuState> {
        let g = self.groups.get(idx)?;
        let edge = g.edge;
        let monitor = g.monitor.clone();
        let mut same: Vec<usize> = (0..self.groups.len())
            .filter(|&i| self.groups[i].edge == edge && self.groups[i].monitor == monitor)
            .collect();
        same.sort_by_key(|&i| self.groups[i].slot);
        let pos = same.iter().position(|&i| i == idx).unwrap_or(0);
        Some(MenuState {
            edge,
            anchored: g.anchor.is_some(),
            can_up: pos > 0,
            can_down: pos + 1 < same.len(),
        })
    }
}

/// What the tab context menu needs to know; copied out so the menu can be
/// shown without holding the `RefCell` borrow (menus run a nested loop).
pub struct MenuState {
    pub edge: Edge,
    pub anchored: bool,
    pub can_up: bool,
    pub can_down: bool,
}

#[derive(Clone, Copy, Debug)]
pub enum MenuCmd {
    NewGroup,
    Edit,
    MoveUp,
    MoveDown,
    Dock(Edge),
    Delete,
}

const MENU_NEW: usize = 10;
const MENU_EDIT: usize = 11;
const MENU_UP: usize = 12;
const MENU_DOWN: usize = 13;
const MENU_DELETE: usize = 14;
const MENU_DOCK_RIGHT: usize = 20;
const MENU_DOCK_LEFT: usize = 21;
const MENU_DOCK_TOP: usize = 22;
const MENU_DOCK_BOTTOM: usize = 23;

#[derive(Clone, Copy, Debug)]
pub enum ItemCmd {
    Open,
    RunAs,
    OpenWith,
    Reveal,
    Properties,
}

const ITEM_OPEN: usize = 30;
const ITEM_RUNAS: usize = 31;
const ITEM_OPENWITH: usize = 32;
const ITEM_REVEAL: usize = 33;
const ITEM_PROPS: usize = 34;

fn menu_item(menu: HMENU, id: usize, label: &str, extra: MENU_ITEM_FLAGS) {
    let w = crate::util::wide_str(label);
    unsafe {
        let _ = AppendMenuW(menu, MF_STRING | extra, id, PCWSTR(w.as_ptr()));
    }
}

fn menu_separator(menu: HMENU) {
    unsafe {
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
    }
}

fn menu_check(on: bool) -> MENU_ITEM_FLAGS {
    if on {
        MF_CHECKED
    } else {
        MENU_ITEM_FLAGS(0)
    }
}

fn menu_gray(enabled: bool) -> MENU_ITEM_FLAGS {
    if enabled {
        MENU_ITEM_FLAGS(0)
    } else {
        MF_GRAYED
    }
}

/// Show the tab context menu at the cursor. Must be called without a borrow.
pub fn show_menu(owner: HWND, st: &MenuState) -> Option<MenuCmd> {
    unsafe {
        let menu = match CreatePopupMenu() {
            Ok(m) => m,
            Err(_) => return None,
        };
        menu_item(menu, MENU_NEW, "New group...", MENU_ITEM_FLAGS(0));
        menu_item(menu, MENU_EDIT, "Edit...", MENU_ITEM_FLAGS(0));
        menu_separator(menu);
        menu_item(menu, MENU_UP, "Move up", menu_gray(st.can_up));
        menu_item(menu, MENU_DOWN, "Move down", menu_gray(st.can_down));
        menu_separator(menu);
        menu_item(
            menu,
            MENU_DOCK_RIGHT,
            "Dock right",
            menu_check(!st.anchored && st.edge == Edge::Right),
        );
        menu_item(
            menu,
            MENU_DOCK_LEFT,
            "Dock left",
            menu_check(!st.anchored && st.edge == Edge::Left),
        );
        menu_item(
            menu,
            MENU_DOCK_TOP,
            "Dock top",
            menu_check(!st.anchored && st.edge == Edge::Top),
        );
        menu_item(
            menu,
            MENU_DOCK_BOTTOM,
            "Dock bottom",
            menu_check(!st.anchored && st.edge == Edge::Bottom),
        );
        menu_separator(menu);
        menu_item(menu, MENU_DELETE, "Delete group...", MENU_ITEM_FLAGS(0));

        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let prev = GetForegroundWindow();
        let _ = SetForegroundWindow(owner);
        let cmd = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_NONOTIFY | TPM_LEFTALIGN | TPM_TOPALIGN,
            pt.x,
            pt.y,
            0,
            owner,
            None,
        )
        .0;
        // The classic popup-menu dance: without this the menu can stick around.
        let _ = PostMessageW(owner, 0, WPARAM(0), windows::Win32::Foundation::LPARAM(0));
        let _ = DestroyMenu(menu);
        // Give focus back to whatever had it (normally the desktop), otherwise
        // hover would stop reaching the tabs after the first menu.
        if !prev.is_invalid() && prev != owner {
            let _ = SetForegroundWindow(prev);
        }

        match cmd as usize {
            MENU_NEW => Some(MenuCmd::NewGroup),
            MENU_EDIT => Some(MenuCmd::Edit),
            MENU_UP => Some(MenuCmd::MoveUp),
            MENU_DOWN => Some(MenuCmd::MoveDown),
            MENU_DOCK_RIGHT => Some(MenuCmd::Dock(Edge::Right)),
            MENU_DOCK_LEFT => Some(MenuCmd::Dock(Edge::Left)),
            MENU_DOCK_TOP => Some(MenuCmd::Dock(Edge::Top)),
            MENU_DOCK_BOTTOM => Some(MenuCmd::Dock(Edge::Bottom)),
            MENU_DELETE => Some(MenuCmd::Delete),
            _ => None,
        }
    }
}

/// "Run as administrator" only makes sense for things the shell can start.
fn can_run_as(path: &Path) -> bool {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    matches!(ext.as_str(), "exe" | "com" | "bat" | "cmd" | "msi" | "lnk")
}

/// Menu for one item in a panel. Folders skip the Open-with and elevation
/// entries, like Explorer does. Must be called without a borrow.
pub fn show_item_menu(owner: HWND, path: &Path, is_dir: bool) -> Option<ItemCmd> {
    unsafe {
        let menu = match CreatePopupMenu() {
            Ok(m) => m,
            Err(_) => return None,
        };
        menu_item(menu, ITEM_OPEN, "Open", MENU_ITEM_FLAGS(0));
        if !is_dir {
            menu_item(
                menu,
                ITEM_RUNAS,
                "Run as administrator",
                menu_gray(can_run_as(path)),
            );
            menu_item(menu, ITEM_OPENWITH, "Open with...", MENU_ITEM_FLAGS(0));
        }
        menu_separator(menu);
        menu_item(menu, ITEM_REVEAL, "Show in Explorer", MENU_ITEM_FLAGS(0));
        menu_item(menu, ITEM_PROPS, "Properties", MENU_ITEM_FLAGS(0));

        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let prev = GetForegroundWindow();
        let _ = SetForegroundWindow(owner);
        let cmd = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_NONOTIFY | TPM_LEFTALIGN | TPM_TOPALIGN,
            pt.x,
            pt.y,
            0,
            owner,
            None,
        )
        .0;
        // The classic popup-menu dance: without this the menu can stick around.
        let _ = PostMessageW(owner, 0, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
        // Give focus back to the desktop, otherwise panel hover stops working.
        if !prev.is_invalid() && prev != owner {
            let _ = SetForegroundWindow(prev);
        }

        match cmd as usize {
            ITEM_OPEN => Some(ItemCmd::Open),
            ITEM_RUNAS => Some(ItemCmd::RunAs),
            ITEM_OPENWITH => Some(ItemCmd::OpenWith),
            ITEM_REVEAL => Some(ItemCmd::Reveal),
            ITEM_PROPS => Some(ItemCmd::Properties),
            _ => None,
        }
    }
}

/// Reject names that the file system cannot store as one folder.
pub fn validate_name(name: &str) -> Result<(), String> {
    if name.is_empty() {
        return Err("The name cannot be empty".to_string());
    }
    if name.chars().count() > 64 {
        return Err("The name is too long".to_string());
    }
    if name == "." || name == ".." {
        return Err("That name is reserved".to_string());
    }
    if name.chars().any(|c| "\\/:*?\"<>|".contains(c)) {
        return Err("A name cannot contain \\ / : * ? \" < > |".to_string());
    }
    Ok(())
}

pub fn point_in(r: RECT, p: POINT) -> bool {
    p.x >= r.left && p.x < r.right && p.y >= r.top && p.y < r.bottom
}

pub fn window_rect(h: HWND) -> RECT {
    let mut r = RECT::default();
    if unsafe { GetWindowRect(h, &mut r) }.is_err() {
        return RECT::default();
    }
    r
}

/// Startup: create one tab per group.
pub fn create_tabs() {
    let n = with(|a| a.groups.len());
    for i in 0..n {
        let h = with(|a| tab::create(a, i));
        if let Some(h) = h {
            with(|a| a.groups[i].tab = h);
        }
    }
}

/// explorer.exe restarted: every window we owned is gone and `Progman` is new.
/// Re-attach and rebuild the tabs.
pub fn respawn() {
    let host = desktop::find_host();
    with(|a| {
        a.host = host.parent;
        a.rebuild();
    });
    crate::log!("desktop host now {}; tabs recreated", host.source);
}

/// The shell sometimes moves `SHELLDLL_DefView` to a `WorkerW` (Win+D, wallpaper
/// changes). If the visible desktop host is not the one we attached to, rebuild.
pub fn check_host() {
    let host = desktop::find_host();
    let stale = with(|a| a.host != host.parent || !desktop::alive(a.host));
    if stale {
        respawn();
    }
}
