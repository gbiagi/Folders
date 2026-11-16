//! One tab handle per group.
//!
//! Tabs live on the desktop window tree (children of `Progman`), so they are
//! only visible when the desktop is, and they never float above games or
//! fullscreen video.

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, EndPaint, InvalidateRect, DT_CENTER, DT_SINGLELINE, DT_VCENTER, HDC, PAINTSTRUCT,
};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetClientRect, GetWindowLongPtrW, SetLayeredWindowAttributes,
    SetWindowLongPtrW, ShowWindow, GWLP_USERDATA, HMENU, LWA_ALPHA, SW_SHOWNOACTIVATE,
    WM_CAPTURECHANGED, WM_ERASEBKGND, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_PAINT,
    WM_RBUTTONUP, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP,
};

use crate::app::{self, App, MenuCmd};
use crate::config::{is_vertical, Edge};
use crate::prompt;
use crate::render::{self, text_at, text_in, with_font};
use crate::{desktop, edit};

pub const HOVER_ALPHA: u8 = 245;

pub fn idx_of(h: HWND) -> Option<usize> {
    let v = unsafe { GetWindowLongPtrW(h, GWLP_USERDATA) };
    if v > 0 {
        Some((v - 1) as usize)
    } else {
        None
    }
}

pub fn create(app: &mut App, idx: usize) -> Option<HWND> {
    let r = app.groups[idx].tab_rect();
    let h = unsafe {
        CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            w!("FoldersTab"),
            PCWSTR::null(),
            WS_POPUP,
            0,
            0,
            r.right - r.left,
            r.bottom - r.top,
            HWND::default(),
            HMENU::default(),
            crate::instance(),
            None,
        )
    }
    .ok()?;

    if !crate::desktop::attach(h, app.host) {
        crate::log!("tab {idx}: could not attach to the desktop, using a floating window");
    }
    unsafe {
        let _ = SetWindowLongPtrW(h, GWLP_USERDATA, (idx + 1) as isize);
        let _ = SetLayeredWindowAttributes(h, COLORREF(0), app.groups[idx].alpha(), LWA_ALPHA);
        let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
    }
    crate::desktop::place(h, r, 14);
    Some(h)
}

/// Move an existing tab after a display change.
pub fn reposition(app: &mut App, idx: usize) {
    let h = app.groups[idx].tab;
    if !crate::desktop::alive(h) {
        if let Some(nh) = create(app, idx) {
            app.groups[idx].tab = nh;
        }
        return;
    }
    let r = app.groups[idx].tab_rect();
    crate::desktop::place(h, r, 14);
}

pub fn set_alpha(h: HWND, alpha: u8) {
    unsafe {
        let _ = SetLayeredWindowAttributes(h, COLORREF(0), alpha, LWA_ALPHA);
    }
}

/// Re-apply per-group opacity and colour after an edit.
pub fn restyle(app: &App, idx: usize) {
    let g = match app.groups.get(idx) {
        Some(g) => g,
        None => return,
    };
    if !desktop::alive(g.tab) {
        return;
    }
    let alpha = if app.hover_tab == Some(idx) {
        HOVER_ALPHA.max(g.alpha())
    } else {
        g.alpha()
    };
    set_alpha(g.tab, alpha);
    unsafe {
        let _ = InvalidateRect(g.tab, None, false);
        if app.open == Some(idx) && desktop::alive(g.panel) {
            let _ = InvalidateRect(g.panel, None, false);
        }
    }
}

pub unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            let _ = app::try_with(|a| paint(a, hwnd));
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_LBUTTONDOWN => {
            let _ = app::try_with(|a| {
                if let Some(i) = idx_of(hwnd) {
                    a.drag_begin(i);
                    SetCapture(hwnd);
                }
            });
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let _ = app::try_with(|a| {
                if let Some(i) = idx_of(hwnd) {
                    if a.drag.is_some() {
                        a.drag_move();
                        return;
                    }
                    if a.hover_tab != Some(i) {
                        a.hover_tab = Some(i);
                        set_alpha(hwnd, HOVER_ALPHA.max(a.groups[i].alpha()));
                        let _ = InvalidateRect(hwnd, None, false);
                    }
                    a.show(i);
                }
            });
            track_leave(hwnd);
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            let _ = app::try_with(|a| {
                if let Some(i) = idx_of(hwnd) {
                    a.hover_tab = None;
                    set_alpha(hwnd, a.groups[i].alpha());
                    let _ = InvalidateRect(hwnd, None, false);
                    a.arm_hide(i);
                }
            });
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let _ = app::try_with(|a| {
                let i = idx_of(hwnd)?;
                if !a.drag_end() {
                    a.toggle(i);
                }
                Some(())
            });
            let _ = ReleaseCapture();
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            // Capture went away without a matching WM_LBUTTONUP: undo the drag.
            let _ = app::try_with(|a| a.drag_cancel());
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            if let Some(i) = idx_of(hwnd) {
                menu(i);
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

/// Right-click menu. Menus and prompts run nested message loops, so they are
/// shown outside the app borrow.
fn menu(idx: usize) {
    let st = match app::try_with(|a| a.menu_state(idx)).flatten() {
        Some(s) => s,
        None => return,
    };
    let owner = app::try_with(|a| a.main).unwrap_or_default();
    let cmd = match app::show_menu(owner, &st) {
        Some(c) => c,
        None => return,
    };
    match cmd {
        MenuCmd::NewGroup => new_group(),
        MenuCmd::Edit => edit_group(idx),
        MenuCmd::MoveUp => {
            let _ = app::try_with(|a| a.move_group(idx, -1));
        }
        MenuCmd::MoveDown => {
            let _ = app::try_with(|a| a.move_group(idx, 1));
        }
        MenuCmd::Dock(edge) => {
            let _ = app::try_with(|a| a.dock(idx, edge));
        }
    }
}

fn new_group() {
    let mut note: Option<String> = None;
    for _ in 0..3 {
        let name = match prompt::ask("New group", "", note.as_deref()) {
            Some(n) => n,
            None => return,
        };
        match app::try_with(|a| a.create_group(&name)).unwrap_or(Err("Busy".to_string())) {
            Ok(_) => return,
            Err(e) => note = Some(e),
        }
    }
}

/// Open the editor: name, collapsed opacity and tab colour.
fn edit_group(idx: usize) {
    let mut values = match app::try_with(|a| {
        a.groups.get(idx).map(|g| edit::Values {
            name: g.name.clone(),
            opacity: g.opacity,
            color: g.color,
        })
    })
    .flatten()
    {
        Some(v) => v,
        None => return,
    };
    let auto = app::try_with(|a| a.groups.get(idx).map(|g| render::accent(g.slot)))
        .flatten()
        .unwrap_or_default();

    let mut note: Option<String> = None;
    for _ in 0..3 {
        let res = match edit::ask("Edit group", &values, auto, note.as_deref()) {
            Some(r) => r,
            None => return,
        };
        values = res;
        let applied =
            app::try_with(|a| a.edit_group(idx, &values.name, values.opacity, values.color))
                .unwrap_or(Err("Busy".to_string()));
        match applied {
            Ok(()) => return,
            Err(e) => note = Some(e),
        }
    }
}

fn track_leave(hwnd: HWND) {
    let mut t = TRACKMOUSEEVENT {
        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
        dwFlags: TME_LEAVE,
        hwndTrack: hwnd,
        dwHoverTime: 0,
    };
    unsafe {
        let _ = TrackMouseEvent(&mut t);
    }
}

fn paint(app: &App, hwnd: HWND) {
    let idx = match idx_of(hwnd) {
        Some(i) => i,
        None => return,
    };
    if idx >= app.groups.len() {
        return;
    }
    let g = &app.groups[idx];
    let hovered = app.hover_tab == Some(idx);

    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let hdc = BeginPaint(hwnd, &mut ps);
        let mut rc = RECT::default();
        let _ = GetClientRect(hwnd, &mut rc);

        let accent = g.accent();
        let bg = if hovered {
            render::rgb(38, 38, 44)
        } else {
            render::rgb(28, 28, 32)
        };
        render::fill(hdc, &rc, bg);

        // Accent bar: on the inner border when docked, along the top when free.
        let mut bar = rc;
        if g.anchor.is_some() {
            bar.bottom = rc.top + 4;
        } else if is_vertical(g.edge) {
            if g.edge == Edge::Right {
                bar.right = rc.left + 4;
            } else {
                bar.left = rc.right - 4;
            }
        } else if g.edge == Edge::Bottom {
            bar.top = rc.bottom - 4;
        } else {
            bar.bottom = rc.top + 4;
        }
        render::fill(hdc, &bar, accent);

        draw_label(hdc, &rc, &g.name, g.vertical(), render::rgb(228, 228, 236));

        let _ = EndPaint(hwnd, &ps);
    }
}

fn draw_label(hdc: HDC, rc: &RECT, name: &str, vertical: bool, color: COLORREF) {
    let pad = 10;
    if vertical {
        // 900 = 90 degrees counter-clockwise: text runs bottom to top.
        let f = render::font(13, 600, "Segoe UI", 900);
        with_font(hdc, f, || {
            let x = rc.left + 21;
            let y = rc.bottom - pad;
            text_at(hdc, name, x, y, color);
        });
    } else {
        let mut r = *rc;
        r.left += pad;
        r.right -= pad;
        let f = render::font(13, 600, "Segoe UI", 0);
        with_font(hdc, f, || {
            text_in(
                hdc,
                name,
                &mut r,
                color,
                DT_CENTER | DT_SINGLELINE | DT_VCENTER,
            );
        });
    }
}
