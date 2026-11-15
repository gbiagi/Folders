//! Application state, shared by every tab and panel window.
//!
//! The UI is single threaded: all window procedures run on the thread that
//! created the message loop, so a thread-local `RefCell` is both safe and free.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;

use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetWindowRect, IsWindowVisible, ShowWindow, SW_HIDE,
};

use crate::config::{self, Config, Edge, CELL_H, CELL_W, PANEL_COLS, PANEL_HEADER, PANEL_PAD};
use crate::groups::{self, Item};
use crate::{desktop, icons, panel, shell, tab};

pub struct Group {
    pub name: String,
    pub dir: PathBuf,
    pub edge: Edge,
    pub slot: usize,
    pub tab: HWND,
    pub panel: HWND,
    pub items: Vec<Item>,
    pub loaded: bool,
    pub stamp: Option<std::time::SystemTime>,
}

impl Group {
    pub fn tab_rect(&self) -> RECT {
        config::tab_rect(self.edge, self.slot)
    }
}

#[allow(dead_code)] // cfg is kept for later write-back of group edits
pub struct App {
    pub cfg: Config,
    pub groups: Vec<Group>,
    pub icons: HashMap<PathBuf, isize>,
    pub open: Option<usize>,
    pub hover: Option<(usize, usize)>,
    pub hover_tab: Option<usize>,
    pub host: HWND,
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
            groups.push(Group {
                name: g.folder.clone(),
                dir,
                edge: g.edge.unwrap_or(Edge::Right),
                slot: g.slot.unwrap_or(0),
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
            host: HWND::default(),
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

        let tab = self.groups[idx].tab_rect();
        let size = config::panel_size(self.groups[idx].items.len());
        let rect = config::panel_rect(self.groups[idx].edge, tab, size);
        let h = self.groups[idx].panel;
        unsafe {
            let _ = ShowWindow(
                h,
                windows::Win32::UI::WindowsAndMessaging::SW_SHOWNOACTIVATE,
            );
        }
        // Place after showing: SetWindowPos(HWND_TOP) on a hidden child does not
        // guarantee the z-order it gets when it becomes visible.
        desktop::place(h, rect, 16);
        if std::env::var("FOLDERS_DEBUG").is_ok() {
            crate::log!("panel {h:?} rect={:?} visible={}", window_rect(h), unsafe {
                IsWindowVisible(h).as_bool()
            });
        }
        self.open = Some(idx);
        self.hover = None;
        crate::log!("open  {idx} {}", self.groups[idx].name);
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
    }

    pub fn hide_all(&mut self) {
        let ids: Vec<usize> = (0..self.groups.len()).collect();
        for i in ids {
            self.hide(i);
        }
    }

    pub fn toggle(&mut self, idx: usize) {
        if self.is_open(idx) && unsafe { IsWindowVisible(self.groups[idx].panel).as_bool() } {
            self.hide(idx);
        } else {
            self.show(idx);
        }
    }

    /// Arm the "mouse left" grace timer on this group's panel.
    pub fn arm_hide(&self, idx: usize) {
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
        let over_panel = point_in(window_rect(h), pt);
        if !over_tab && !over_panel {
            self.hide(idx);
        }
    }

    /// Item under a point in panel client coordinates.
    pub fn item_at(&self, idx: usize, x: i32, y: i32) -> Option<usize> {
        if y < PANEL_HEADER || x < PANEL_PAD {
            return None;
        }
        let col = (x - PANEL_PAD) / CELL_W;
        let row = (y - PANEL_HEADER) / CELL_H;
        if col < 0 || col >= PANEL_COLS || row < 0 {
            return None;
        }
        let i = (row * PANEL_COLS + col) as usize;
        if i < self.groups[idx].items.len() {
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
        for g in a.groups.iter_mut() {
            if desktop::alive(g.tab) {
                unsafe {
                    let _ = windows::Win32::UI::WindowsAndMessaging::DestroyWindow(g.tab);
                }
            }
            if desktop::alive(g.panel) {
                unsafe {
                    let _ = windows::Win32::UI::WindowsAndMessaging::DestroyWindow(g.panel);
                }
            }
            g.tab = HWND::default();
            g.panel = HWND::default();
        }
        a.host = host.parent;
        a.open = None;
        a.hover = None;
        a.hover_tab = None;
    });
    create_tabs();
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
