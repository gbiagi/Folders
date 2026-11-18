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
    IDC_SIZEWE, LWA_ALPHA, WM_CAPTURECHANGED, WM_ERASEBKGND, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MOUSEMOVE, WM_PAINT, WM_SETCURSOR, WM_TIMER, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_POPUP,
};

use crate::app::{self, App};
use crate::config::{CELL_H, CELL_W, PANEL_GRIP, PANEL_HEADER, PANEL_PAD};
use crate::render::{self, text_in, with_font};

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
                    let hit = if grip {
                        None
                    } else {
                        let mut c = pt;
                        let _ = ScreenToClient(hwnd, &mut c);
                        a.item_at(i, c.x, c.y).map(|n| (i, n))
                    };
                    if a.grip_hot != hot {
                        a.grip_hot = hot;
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
            let _ = app::try_with(|a| {
                if resizing {
                    a.resize_end();
                    return;
                }
                if let Some(i) = index(hwnd) {
                    let mut pt = POINT::default();
                    let _ = GetCursorPos(&mut pt);
                    let _ = ScreenToClient(hwnd, &mut pt);
                    if let Some(n) = a.item_at(i, pt.x, pt.y) {
                        a.launch(i, n);
                    }
                }
            });
            if resizing {
                let _ = ReleaseCapture();
            }
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            // Capture went away without a matching button-up: undo the resize.
            let _ = app::try_with(|a| a.resize_cancel());
            LRESULT(0)
        }
        WM_SETCURSOR if (lp.0 as u32 & 0xFFFF) as u32 == HTCLIENT => {
            let grip = app::try_with(|a| match index(hwnd) {
                Some(_) if a.resize.is_some() => true,
                Some(i) => {
                    let mut pt = POINT::default();
                    let _ = GetCursorPos(&mut pt);
                    a.grip_at(i, pt.x, pt.y)
                }
                None => false,
            })
            .unwrap_or(false);
            if grip {
                if let Ok(c) = LoadCursorW(None, IDC_SIZEWE) {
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
            right: rc.right - PANEL_PAD,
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
