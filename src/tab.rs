//! One tab handle per group.
//!
//! Tabs live on the desktop window tree (children of `Progman`), so they are
//! only visible when the desktop is, and they never float above games or
//! fullscreen video.

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateRectRgn, CreateRoundRectRgn, EndPaint, InvalidateRect, RestoreDC, SaveDC,
    SetGraphicsMode, SetWindowRgn, SetWorldTransform, DT_CENTER, DT_LEFT, DT_RIGHT, DT_SINGLELINE,
    DT_VCENTER, GM_ADVANCED, HDC, PAINTSTRUCT, XFORM,
};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetClientRect, GetWindowLongPtrW, SetLayeredWindowAttributes,
    SetWindowLongPtrW, ShowWindow, GWLP_USERDATA, HMENU, LWA_ALPHA, SW_SHOWNOACTIVATE,
    WM_CAPTURECHANGED, WM_DESTROY, WM_DPICHANGED, WM_DPICHANGED_AFTERPARENT, WM_ERASEBKGND,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_PAINT, WM_RBUTTONUP, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP,
};

use crate::app::{self, App, Group, MenuCmd};
use crate::config::{self, Align, Edge, Scale, TabStyle};
use crate::prompt;
use crate::render::{self, text_in, with_font};
use crate::{desktop, drop, edit};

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
    let scale = app.groups[idx].scale();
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
    // `place` rounds nothing for tabs (`radius = 0`); the silhouette comes from
    // the group style and has to be applied after the window has its size.
    crate::desktop::place(h, r, 0);
    apply_shape(h, &app.groups[idx].style, scale);
    // Desktop icons can be dropped straight onto the handle: the files move
    // into this group's folder.
    drop::install(h, idx);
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
    let scale = app.groups[idx].scale();
    crate::desktop::place(h, r, 0);
    // The size may have changed (rotation when docking), so the region is rebuilt.
    apply_shape(h, &app.groups[idx].style, scale);
}

pub fn set_alpha(h: HWND, alpha: u8) {
    unsafe {
        let _ = SetLayeredWindowAttributes(h, COLORREF(0), alpha, LWA_ALPHA);
    }
}

/// Clip a tab window to the shape chosen in the editor. The region is window
/// relative, so it survives moves and display changes.
pub fn apply_shape(h: HWND, style: &TabStyle, scale: Scale) {
    let mut rc = RECT::default();
    unsafe {
        let _ = GetClientRect(h, &mut rc);
        let (w, ht) = (rc.right.max(1), rc.bottom.max(1));
        let radius = style.radius(w, ht, scale);
        let rgn = if radius > 0 {
            CreateRoundRectRgn(0, 0, w + 1, ht + 1, radius * 2, radius * 2)
        } else {
            CreateRectRgn(0, 0, w + 1, ht + 1)
        };
        let _ = SetWindowRgn(h, rgn, true);
    }
}

/// Re-apply per-group opacity, shape and colour after an edit.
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
    apply_shape(g.tab, &g.style, g.scale());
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
        WM_DPICHANGED | WM_DPICHANGED_AFTERPARENT => {
            // Settings > Scale, or this tab landed on another display: re-read
            // the cached density and let every window re-place itself.
            let _ = app::try_with(|a| a.reflow());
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
        WM_DESTROY => {
            // OLE holds a reference to the drop target until it is revoked.
            drop::remove(hwnd);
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
        MenuCmd::Delete => delete_group(idx),
    }
}

/// Ask for a name and create the group. Also reachable from the tray menu, so a
/// window with no tabs left is not a dead end.
pub fn new_group() {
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

/// Delete a group: confirm with the item count, then send its folder to the
/// Recycle Bin. Nothing is removed until the shell accepts the folder.
fn delete_group(idx: usize) {
    let info =
        app::try_with(|a| a.groups.get(idx).map(|g| (g.name.clone(), g.dir.clone()))).flatten();
    let (name, dir) = match info {
        Some(v) => v,
        None => return,
    };

    // The panel's own count, so the confirmation is concrete. A folder that has
    // already disappeared has nothing to recycle; only the tab goes.
    let body = if dir.is_dir() {
        let count = crate::groups::scan(&dir).items.len();
        let subject = match count {
            0 => "The empty folder".to_string(),
            1 => "The folder and its 1 item".to_string(),
            n => format!("The folder and its {n} items"),
        };
        format!(
            "{subject} will move to the Recycle Bin; you can restore everything from there.\n\n{}",
            dir.display()
        )
    } else {
        format!(
            "The folder is already gone, so only the tab will be removed.\n\n{}",
            dir.display()
        )
    };
    if !prompt::confirm(&format!("Delete \"{name}\"?"), &body, "Delete") {
        return;
    }

    match app::try_with(|a| a.delete_group(idx)).unwrap_or(Err("Folders is busy".to_string())) {
        Ok(()) => {}
        Err(e) => prompt::alert(&format!("Could not delete \"{name}\""), &e),
    }
}

/// Open the editor: name, opacity, colour and tab shape/typography.
fn edit_group(idx: usize) {
    let mut values = match app::try_with(|a| {
        a.groups.get(idx).map(|g| edit::Values {
            name: g.name.clone(),
            opacity: g.opacity,
            color: g.color,
            style: g.style.clone(),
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
        let applied = app::try_with(|a| {
            a.edit_group(
                idx,
                &values.name,
                values.opacity,
                values.color,
                values.style.clone(),
            )
        })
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

    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let hdc = BeginPaint(hwnd, &mut ps);
        let mut rc = RECT::default();
        let _ = GetClientRect(hwnd, &mut rc);

        paint_face(
            hdc,
            &rc,
            &g.name,
            g.accent(),
            &g.style,
            g.vertical(),
            app.hover_tab == Some(idx),
            app.drop_hot == Some(idx),
            bar_of(g),
            g.scale(),
        );

        let _ = EndPaint(hwnd, &ps);
    }
}

/// Which side of the tab carries the accent strip.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Bar {
    Top,
    Bottom,
    Left,
    Right,
}

pub fn bar_of(g: &Group) -> Bar {
    if g.anchor.is_some() {
        Bar::Top
    } else if config::is_vertical(g.edge) {
        if g.edge == Edge::Right {
            Bar::Left
        } else {
            Bar::Right
        }
    } else if g.edge == Edge::Bottom {
        Bar::Bottom
    } else {
        Bar::Top
    }
}

/// Draw a tab handle. Shared by the real tab windows and the editor preview.
#[allow(clippy::too_many_arguments)]
pub fn paint_face(
    hdc: HDC,
    rc: &RECT,
    name: &str,
    accent: COLORREF,
    style: &TabStyle,
    vertical: bool,
    hovered: bool,
    dropping: bool,
    bar: Bar,
    scale: Scale,
) {
    let bg = if dropping {
        render::rgb(44, 48, 46)
    } else if hovered {
        render::rgb(38, 38, 44)
    } else {
        render::rgb(28, 28, 32)
    };
    render::fill(hdc, rc, bg);

    let strip_w = scale.px(4).max(2);
    let mut strip = *rc;
    match bar {
        Bar::Top => strip.bottom = rc.top + strip_w,
        Bar::Bottom => strip.top = rc.bottom - strip_w,
        Bar::Left => strip.right = rc.left + strip_w,
        Bar::Right => strip.left = rc.right - strip_w,
    }
    render::fill(hdc, &strip, accent);

    // A drop target answers the drag with a frame, not just a lighter face:
    // the drag cursor is over the tab and the label alone is easy to miss.
    if dropping {
        outline(hdc, rc, accent, scale);
    }

    draw_label(hdc, rc, name, style, vertical, scale);
}

fn outline(hdc: HDC, rc: &RECT, color: COLORREF, scale: Scale) {
    let t = scale.px(2).max(1);
    let band = |l: i32, top: i32, r: i32, bottom: i32| RECT {
        left: l,
        top,
        right: r,
        bottom,
    };
    for edge in [
        band(rc.left, rc.top, rc.right, rc.top + t),
        band(rc.left, rc.bottom - t, rc.right, rc.bottom),
        band(rc.left, rc.top + t, rc.left + t, rc.bottom - t),
        band(rc.right - t, rc.top + t, rc.right, rc.bottom - t),
    ] {
        render::fill(hdc, &edge, color);
    }
}

fn draw_label(hdc: HDC, rc: &RECT, name: &str, style: &TabStyle, vertical: bool, scale: Scale) {
    let pad = scale.px(8);
    let weight = if style.bold { 600 } else { 400 };
    let color = render::rgb(228, 228, 236);
    let fmt = match style.align {
        Align::Start => DT_LEFT,
        Align::Center => DT_CENTER,
        Align::End => DT_RIGHT,
    } | DT_SINGLELINE
        | DT_VCENTER;

    let f = render::font(scale.px(style.size).max(1), weight, &style.font, 0);
    with_font(hdc, f, || {
        if vertical {
            // Turn the coordinate space instead of the glyphs: logical `x` runs
            // bottom to top and logical `y` left to right, so the normal
            // horizontal layout lands centred across the tab and aligned along
            // it, exactly like the horizontal tab.
            unsafe {
                let saved = SaveDC(hdc);
                let _ = SetGraphicsMode(hdc, GM_ADVANCED);
                let xf = XFORM {
                    eM11: 0.0,
                    eM12: -1.0,
                    eM21: 1.0,
                    eM22: 0.0,
                    eDx: rc.left as f32,
                    eDy: rc.bottom as f32,
                };
                let _ = SetWorldTransform(hdc, &xf);
                let mut r = RECT {
                    left: pad,
                    top: 0,
                    right: rc.bottom - rc.top - pad,
                    bottom: rc.right - rc.left,
                };
                text_in(hdc, name, &mut r, color, fmt);
                let _ = RestoreDC(hdc, saved);
            }
        } else {
            let mut r = *rc;
            r.left += pad;
            r.right -= pad;
            text_in(hdc, name, &mut r, color, fmt);
        }
    });
}
