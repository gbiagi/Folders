//! One panel per group: a grid of the group's items.

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, EndPaint, InvalidateRect, ScreenToClient, DT_CENTER, DT_END_ELLIPSIS,
    DT_SINGLELINE, DT_WORDBREAK, HDC, PAINTSTRUCT,
};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetClientRect, GetCursorPos, GetWindowLongPtrW, LoadCursorW,
    SetCursor, SetLayeredWindowAttributes, SetWindowLongPtrW, GWLP_USERDATA, HMENU, HTCLIENT,
    IDC_HAND, IDC_SIZEWE, LWA_ALPHA, WM_CAPTURECHANGED, WM_ERASEBKGND, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MOUSEMOVE, WM_PAINT, WM_RBUTTONUP, WM_SETCURSOR, WM_TIMER, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP,
};

use crate::app::{self, App};
use crate::config::{CELL_H, CELL_W, PANEL_GRIP, PANEL_HEADER, PANEL_PAD};
use crate::render::{self, text_in, with_font};
use crate::{prompt, shell};

pub fn create(app: &mut App, idx: usize) -> Option<HWND> {
    let h = unsafe {
        CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            w!("FoldersPanel"),
            PCWSTR::null(),
            WS_POPUP,
            0,
            0,
            200,
            200,
            HWND::default(),
            HMENU::default(),
            crate::instance(),
            None,
        )
    }
    .ok()?;

    if !crate::desktop::attach(h, app.host) {
        crate::log!("panel {idx}: could not attach to the desktop");
    }

    unsafe {
        let _ = SetWindowLongPtrW(h, GWLP_USERDATA, (idx + 1) as isize);
        let _ = SetLayeredWindowAttributes(h, COLORREF(0), 255, LWA_ALPHA);
    }
    Some(h)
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
                if let Some(i) = index(hwnd) {
                    let mut pt = POINT::default();
                    let _ = GetCursorPos(&mut pt);
                    if a.resize_begin(i, pt.x) {
                        SetCapture(hwnd);
                    }
                }
            });
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let _ = app::try_with(|a| {
                if let Some(i) = index(hwnd) {
                    a.cancel_hide(i);
                    let mut pt = POINT::default();
                    let _ = GetCursorPos(&mut pt);
                    if a.resize.is_some() {
                        a.resize_move();
                        return;
                    }
                    let grip = a.grip_at(i, pt.x, pt.y);
                    let hot = if grip { Some(i) } else { None };
                    let mut c = pt;
                    let _ = ScreenToClient(hwnd, &mut c);
                    let folder = if grip || !over_folder(hwnd, c) {
                        None
                    } else {
                        Some(i)
                    };
                    let hit = if grip || folder.is_some() {
                        None
                    } else {
                        a.item_at(i, c.x, c.y).map(|n| (i, n))
                    };
                    if a.grip_hot != hot {
                        a.grip_hot = hot;
                        let _ = InvalidateRect(hwnd, None, false);
                    }
                    if a.folder_hot != folder {
                        a.folder_hot = folder;
                        let _ = InvalidateRect(hwnd, None, false);
                    }
                    if a.hover != hit {
                        a.hover = hit;
                        let _ = InvalidateRect(hwnd, None, false);
                    }
                }
            });
            track_leave(hwnd);
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            let _ = app::try_with(|a| {
                if let Some(i) = index(hwnd) {
                    a.hover = None;
                    a.grip_hot = None;
                    a.folder_hot = None;
                    let _ = InvalidateRect(hwnd, None, false);
                    if a.resize.is_none() {
                        a.arm_hide(i);
                    }
                }
            });
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let resizing = app::try_with(|a| a.resize.is_some()).unwrap_or(false);
            let mut folder: Option<usize> = None;
            let _ = app::try_with(|a| {
                if resizing {
                    a.resize_end();
                    return;
                }
                if let Some(i) = index(hwnd) {
                    let mut pt = POINT::default();
                    let _ = GetCursorPos(&mut pt);
                    let _ = ScreenToClient(hwnd, &mut pt);
                    if over_folder(hwnd, pt) {
                        folder = Some(i);
                        return;
                    }
                    if let Some(n) = a.item_at(i, pt.x, pt.y) {
                        a.launch(i, n);
                    }
                }
            });
            if resizing {
                let _ = ReleaseCapture();
            }
            if let Some(i) = folder {
                open_folder(i);
            }
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            let mut target: Option<(usize, std::path::PathBuf, bool)> = None;
            let _ = app::try_with(|a| {
                if let Some(i) = index(hwnd) {
                    // Keep the panel alive while the menu is open: the cursor is
                    // on the popup, outside the panel, so the hide timer would
                    // otherwise close it underneath the menu.
                    a.cancel_hide(i);
                    let mut pt = POINT::default();
                    let _ = GetCursorPos(&mut pt);
                    let _ = ScreenToClient(hwnd, &mut pt);
                    if let Some(n) = a.item_at(i, pt.x, pt.y) {
                        if let Some(it) = a.groups[i].items.get(n) {
                            target = Some((i, it.path.clone(), it.is_dir));
                        }
                    }
                }
            });
            if let Some((i, path, is_dir)) = target {
                let _ = app::try_with(|a| a.menu_open = true);
                let cmd = app::show_item_menu(hwnd, &path, is_dir);
                let _ = app::try_with(|a| a.menu_open = false);
                match cmd {
                    Some(cmd) => {
                        let _ = app::try_with(|a| a.hide(i));
                        if let Err(e) = run_item(cmd, &path) {
                            crate::log!("{e}");
                            prompt::alert("Could not run this item", &e);
                        }
                    }
                    // Dismissed: the popup owned the cursor, so the panel's own
                    // leave tracking may have missed it. Let the timer decide.
                    None => {
                        let _ = app::try_with(|a| a.arm_hide(i));
                    }
                }
            }
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            // Capture went away without a matching button-up: undo the resize.
            let _ = app::try_with(|a| a.resize_cancel());
            LRESULT(0)
        }
        WM_SETCURSOR if (lp.0 as u32 & 0xFFFF) as u32 == HTCLIENT => {
            let (grip, hand) = app::try_with(|a| match index(hwnd) {
                Some(_) if a.resize.is_some() => (true, false),
                Some(i) => {
                    let mut pt = POINT::default();
                    let _ = GetCursorPos(&mut pt);
                    let grip = a.grip_at(i, pt.x, pt.y);
                    let _ = ScreenToClient(hwnd, &mut pt);
                    (grip, !grip && over_folder(hwnd, pt))
                }
                None => (false, false),
            })
            .unwrap_or((false, false));
            if grip {
                if let Ok(c) = LoadCursorW(None, IDC_SIZEWE) {
                    let _ = SetCursor(c);
                }
                return LRESULT(1);
            }
            if hand {
                if let Ok(c) = LoadCursorW(None, IDC_HAND) {
                    let _ = SetCursor(c);
                }
                return LRESULT(1);
            }
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_TIMER if wp.0 == 2 => {
            let _ = app::try_with(|a| {
                if let Some(i) = index(hwnd) {
                    a.maybe_hide(i);
                }
            });
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

fn index(h: HWND) -> Option<usize> {
    let v = unsafe { GetWindowLongPtrW(h, GWLP_USERDATA) };
    if v > 0 {
        Some((v - 1) as usize)
    } else {
        None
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

/// The "open group folder" button, at the end of the panel's title line.
fn folder_rect(rc: &RECT) -> RECT {
    let size = 24;
    RECT {
        left: rc.right - PANEL_PAD - size,
        top: rc.top + 12,
        right: rc.right - PANEL_PAD,
        bottom: rc.top + 12 + size,
    }
}

fn over_folder(hwnd: HWND, client: POINT) -> bool {
    let mut rc = RECT::default();
    unsafe {
        let _ = GetClientRect(hwnd, &mut rc);
    }
    app::point_in(folder_rect(&rc), client)
}

fn open_folder(idx: usize) {
    let dir = app::try_with(|a| a.groups.get(idx).map(|g| g.dir.clone())).flatten();
    if let Some(dir) = dir {
        if !shell::launch(&dir) {
            crate::log!("could not open {}", dir.display());
        }
        let _ = app::try_with(|a| a.hide(idx));
    }
}

fn run_item(cmd: app::ItemCmd, path: &std::path::Path) -> Result<(), String> {
    use app::ItemCmd;
    match cmd {
        ItemCmd::Open => shell::open(path),
        ItemCmd::RunAs => shell::run_as_admin(path),
        ItemCmd::OpenWith => shell::open_with(path),
        ItemCmd::Reveal => shell::reveal(path),
        ItemCmd::Properties => shell::properties(path),
    }
}

fn paint(app: &App, hwnd: HWND) {
    let idx = match index(hwnd) {
        Some(i) => i,
        None => return,
    };
    if idx >= app.groups.len() {
        return;
    }
    let g = &app.groups[idx];
    let items = &g.items;
    let accent = g.accent();

    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let hdc = BeginPaint(hwnd, &mut ps);
        let mut rc = RECT::default();
        let _ = GetClientRect(hwnd, &mut rc);

        render::fill(hdc, &rc, render::rgb(24, 24, 27));

        let mut bar = rc;
        bar.bottom = rc.top + 3;
        render::fill(hdc, &bar, accent);

        // header
        let mut title = RECT {
            left: rc.left + PANEL_PAD + 4,
            top: rc.top + 10,
            right: rc.right - PANEL_PAD - 30,
            bottom: rc.top + 40,
        };
        let f = render::font(23, 600, "Segoe UI", 0);
        with_font(hdc, f, || {
            text_in(
                hdc,
                &g.name,
                &mut title,
                render::rgb(244, 244, 248),
                DT_SINGLELINE | DT_END_ELLIPSIS,
            );
        });
        paint_folder_button(app, hdc, &rc, idx);

        let mut sub = RECT {
            left: rc.left + PANEL_PAD + 4,
            top: rc.top + 40,
            right: rc.right - PANEL_PAD,
            bottom: rc.top + 56,
        };
        let count = items.len();
        let sub_text = if count == 1 {
            "1 item".to_string()
        } else {
            format!("{count} items")
        };
        let f = render::font(12, 400, "Segoe UI", 0);
        with_font(hdc, f, || {
            text_in(
                hdc,
                &sub_text,
                &mut sub,
                render::rgb(148, 148, 158),
                DT_SINGLELINE,
            );
        });

        let mut line = rc;
        line.top = PANEL_HEADER - 1;
        line.bottom = PANEL_HEADER;
        line.left += PANEL_PAD;
        line.right -= PANEL_PAD;
        render::fill(hdc, &line, render::rgb(48, 48, 55));

        paint_grips(app, hdc, &rc, idx);

        if items.is_empty() {
            let mut r = RECT {
                left: rc.left + PANEL_PAD,
                top: PANEL_HEADER + 40,
                right: rc.right - PANEL_PAD,
                bottom: PANEL_HEADER + 80,
            };
            let f = render::font(13, 400, "Segoe UI", 0);
            with_font(hdc, f, || {
                text_in(
                    hdc,
                    "This folder is empty",
                    &mut r,
                    render::rgb(130, 130, 142),
                    DT_CENTER,
                );
            });
            let _ = EndPaint(hwnd, &ps);
            return;
        }

        let label_font = render::font(12, 400, "Segoe UI", 0);
        let cols = g.cols.max(1);
        for (i, item) in items.iter().enumerate() {
            let col = (i as i32) % cols;
            let row = (i as i32) / cols;
            let x = rc.left + PANEL_PAD + col * CELL_W;
            let y = rc.top + PANEL_HEADER + row * CELL_H;

            if app.hover == Some((idx, i)) {
                let hl = RECT {
                    left: x + 2,
                    top: y + 2,
                    right: x + CELL_W - 2,
                    bottom: y + CELL_H - 4,
                };
                render::round_fill(hdc, &hl, 8, render::rgb(44, 44, 52));
            }

            let icon_size = 44;
            render::icon(
                hdc,
                item.icon,
                x + (CELL_W - icon_size) / 2,
                y + 6,
                icon_size,
            );

            let mut lr = RECT {
                left: x + 3,
                top: y + 54,
                right: x + CELL_W - 3,
                bottom: y + CELL_H - 4,
            };
            with_font(hdc, label_font, || {
                text_in(
                    hdc,
                    &item.name,
                    &mut lr,
                    render::rgb(214, 214, 222),
                    DT_CENTER | DT_WORDBREAK | DT_END_ELLIPSIS,
                );
            });
        }

        let _ = EndPaint(hwnd, &ps);
    }
}

/// An open folder, traced from the 24 px SVG at
/// `svgrepo.com/show/499604/folder-open.svg`: outer silhouette, the opening
/// behind the flap, and the flap itself.
const OPEN_FOLDER_OUTER: [(f32, f32); 14] = [
    (2.0, 6.0),
    (5.0, 3.0),
    (7.75, 3.0),
    (10.62, 4.21),
    (11.72, 5.34),
    (12.44, 5.65),
    (16.44, 5.65),
    (20.43, 9.36),
    (21.98, 12.93),
    (20.15, 17.49),
    (16.44, 20.0),
    (6.0, 20.0),
    (3.15, 18.81),
    (2.0, 16.0),
];

const OPEN_FOLDER_HOLE: [(f32, f32); 12] = [
    (18.38, 9.18),
    (16.44, 7.65),
    (12.44, 7.65),
    (10.29, 6.74),
    (9.18, 5.6),
    (8.29, 5.22),
    (7.75, 5.0),
    (5.0, 5.0),
    (4.0, 6.0),
    (4.0, 14.45),
    (5.04, 11.25),
    (7.89, 9.18),
];

const OPEN_FOLDER_FLAP: [(f32, f32); 8] = [
    (5.03, 17.75),
    (6.94, 11.87),
    (7.89, 11.18),
    (19.44, 11.18),
    (20.12, 12.18),
    (18.3, 16.74),
    (16.44, 18.0),
    (6.0, 18.0),
];

/// The header's "open group folder" button. The glyph is three filled
/// polygons in the icon's own 24 px design space, so it is drawn in code and
/// needs no bitmap or resource.
fn paint_folder_button(app: &App, hdc: HDC, rc: &RECT, idx: usize) {
    let b = folder_rect(rc);
    let hot = app.folder_hot == Some(idx);
    let bg = if hot {
        render::rgb(44, 44, 52)
    } else {
        render::rgb(24, 24, 27)
    };
    if hot {
        render::round_fill(hdc, &b, 6, bg);
    }
    let ink = if hot {
        render::rgb(240, 240, 248)
    } else {
        render::rgb(206, 206, 216)
    };
    // 24 px design space scaled to 18 px, inset 4 px in the 24 px button.
    let (x, y) = (b.left + 4, b.top + 4);
    render::polygon(hdc, &glyph(&OPEN_FOLDER_OUTER, x, y), ink);
    render::polygon(hdc, &glyph(&OPEN_FOLDER_HOLE, x, y), bg);
    render::polygon(hdc, &glyph(&OPEN_FOLDER_FLAP, x, y), ink);
}

/// Map a glyph's outline from its design space to device pixels.
fn glyph<const N: usize>(src: &[(f32, f32); N], x: i32, y: i32) -> [POINT; N] {
    std::array::from_fn(|i| POINT {
        x: x + (src[i].0 * 0.75).round() as i32,
        y: y + (src[i].1 * 0.75).round() as i32,
    })
}

/// Hint for the drag handles: a short bar on each edge that can move.
fn paint_grips(app: &App, hdc: HDC, rc: &RECT, idx: usize) {
    let (left, right) = app.grip_edges(idx);
    if !left && !right {
        return;
    }
    let color = if app.grip_hot == Some(idx) {
        render::rgb(152, 152, 168)
    } else {
        render::rgb(60, 60, 70)
    };
    let h = 44;
    let top = (rc.top + rc.bottom - h) / 2;
    let (inset, outer) = (PANEL_GRIP - 3, PANEL_GRIP);
    if left {
        let g = RECT {
            left: rc.left + inset,
            top,
            right: rc.left + outer,
            bottom: top + h,
        };
        render::round_fill(hdc, &g, 2, color);
    }
    if right {
        let g = RECT {
            left: rc.right - outer,
            top,
            right: rc.right - inset,
            bottom: top + h,
        };
        render::round_fill(hdc, &g, 2, color);
    }
}
