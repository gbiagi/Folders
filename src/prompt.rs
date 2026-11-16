//! A tiny modal text prompt (the Windows dialog templates are not worth the
//! trouble here): dark popup with an `EDIT` control, Enter saves, Esc cancels.
//!
//! `ask()` runs a nested message loop, so callers must not hold the `App`
//! borrow while the prompt is open.

use std::cell::{Cell, RefCell};
use std::mem::transmute;

use windows::core::w;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateSolidBrush, DeleteObject, EndPaint, GetMonitorInfoW, InvalidateRect,
    MonitorFromPoint, SetBkColor, SetTextColor, HBRUSH, HDC, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    PAINTSTRUCT,
};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SetFocus, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_ESCAPE, VK_RETURN,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallWindowProcW, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
    GetClientRect, GetMessageW, GetParent, GetWindowLongPtrW, GetWindowTextW, PostQuitMessage,
    SendMessageW, SetForegroundWindow, SetWindowLongPtrW, SetWindowTextW, ShowWindow,
    TranslateMessage, GWLP_USERDATA, GWLP_WNDPROC, HMENU, MSG, SW_SHOW, WINDOW_EX_STYLE,
    WINDOW_STYLE, WM_ACTIVATE, WM_CLOSE, WM_CTLCOLOREDIT, WM_DESTROY, WM_ERASEBKGND, WM_KEYDOWN,
    WM_LBUTTONUP, WM_MOUSEMOVE, WM_PAINT, WM_QUIT, WM_SETFONT, WNDPROC, WS_CHILD, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_POPUP, WS_TABSTOP, WS_VISIBLE,
};

use crate::render::{self, with_font};

const W: i32 = 430;
const H: i32 = 186;
const EDIT_H: i32 = 26;

const SAVE: (i32, i32, i32, i32) = (326, 132, 408, 164);
const CANCEL: (i32, i32, i32, i32) = (232, 132, 314, 164);

type Proc = unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT;

thread_local! {
    static OUT: RefCell<Option<String>> = const { RefCell::new(None) };
    static DONE: Cell<bool> = const { Cell::new(false) };
}

struct Prompt {
    edit: HWND,
    font: windows::Win32::Graphics::Gdi::HFONT,
    brush: HBRUSH,
    title: String,
    note: String,
    hover: u8, // 0 none, 1 cancel, 2 save
    old_edit_proc: WNDPROC,
}

fn state(hwnd: HWND) -> Option<&'static mut Prompt> {
    let p = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut Prompt;
    if p.is_null() {
        None
    } else {
        Some(unsafe { &mut *p })
    }
}

/// Ask for one line of text. Returns `None` when the user cancels.
pub fn ask(title: &str, initial: &str, note: Option<&str>) -> Option<String> {
    unsafe {
        DONE.with(|d| d.set(false));
        OUT.with(|o| *o.borrow_mut() = None);

        // Centre on the monitor the cursor is on.
        let mut pt = POINT::default();
        let _ = windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut pt);
        let mon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let _ = GetMonitorInfoW(mon, &mut mi);
        let wa = mi.rcWork;
        let x = wa.left + (wa.right - wa.left - W) / 2;
        let y = wa.top + (wa.bottom - wa.top - H) / 2;

        let win = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            w!("FoldersPrompt"),
            w!("Folders"),
            WS_POPUP,
            x,
            y,
            W,
            H,
            HWND::default(),
            HMENU::default(),
            crate::instance(),
            None,
        )
        .ok()?;

        let font = render::font(14, 400, "Segoe UI", 0);
        let brush = CreateSolidBrush(render::rgb(44, 44, 52));
        let edit = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("EDIT"),
            w!(""),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(0x0080), // ES_AUTOHSCROLL
            30,
            58,
            W - 60,
            EDIT_H,
            win,
            HMENU(1 as *mut core::ffi::c_void),
            crate::instance(),
            None,
        )
        .ok()?;

        let st = Box::into_raw(Box::new(Prompt {
            edit,
            font,
            brush,
            title: title.to_string(),
            note: note.unwrap_or("").to_string(),
            hover: 0,
            old_edit_proc: None,
        }));
        SetWindowLongPtrW(win, GWLP_USERDATA, st as isize);

        let prev = SetWindowLongPtrW(edit, GWLP_WNDPROC, transmute::<Proc, isize>(edit_proc));
        (*st).old_edit_proc = transmute::<isize, WNDPROC>(prev);

        let initial_w = crate::util::wide_str(initial);
        let _ = SetWindowTextW(edit, windows::core::PCWSTR(initial_w.as_ptr()));
        SendMessageW(edit, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));
        SendMessageW(edit, 0x00B1, WPARAM(0), LPARAM(-1)); // EM_SETSEL: select all

        let _ = ShowWindow(win, SW_SHOW);
        let _ = SetForegroundWindow(win);
        let _ = SetFocus(edit);

        let mut msg = MSG::default();
        while !DONE.with(|d| d.get()) {
            let more = GetMessageW(&mut msg, None, 0, 0).as_bool();
            if !more {
                break;
            }
            if msg.message == WM_QUIT {
                PostQuitMessage(msg.wParam.0 as i32);
                break;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        if !DONE.with(|d| d.get()) {
            // Quit or a lost window: clean up whatever is left.
            let _ = DestroyWindow(win);
        }
        OUT.with(|o| o.borrow_mut().take())
    }
}

unsafe fn finish(win: HWND, ok: bool) {
    if ok {
        let text = state(win).map(|s| read_text(s.edit)).unwrap_or_default();
        OUT.with(|o| *o.borrow_mut() = Some(text));
    } else {
        OUT.with(|o| *o.borrow_mut() = None);
    }
    DONE.with(|d| d.set(true));
    let _ = DestroyWindow(win);
}

fn read_text(edit: HWND) -> String {
    let mut buf = [0u16; 512];
    let n = unsafe { GetWindowTextW(edit, &mut buf) };
    let n = n.max(0) as usize;
    String::from_utf16_lossy(&buf[..n.min(buf.len())])
        .trim()
        .to_string()
}

unsafe extern "system" fn edit_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let parent = GetParent(hwnd).unwrap_or_default();
    if msg == WM_KEYDOWN {
        let vk = wp.0 as u16;
        if vk == VK_RETURN.0 {
            finish(parent, true);
            return LRESULT(0);
        }
        if vk == VK_ESCAPE.0 {
            finish(parent, false);
            return LRESULT(0);
        }
    }
    let old = state(parent).map(|s| s.old_edit_proc).unwrap_or(None);
    CallWindowProcW(old, hwnd, msg, wp, lp)
}

pub unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            paint(hwnd);
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_CTLCOLOREDIT => {
            let hdc = HDC(wp.0 as *mut core::ffi::c_void);
            let _ = SetTextColor(hdc, render::rgb(232, 232, 240));
            let _ = SetBkColor(hdc, render::rgb(44, 44, 52));
            let brush = state(hwnd).map(|s| s.brush.0 as isize).unwrap_or(0);
            LRESULT(brush)
        }
        WM_MOUSEMOVE => {
            if let Some(s) = state(hwnd) {
                let mut pt = POINT::default();
                let _ = windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut pt);
                let mut rc = RECT::default();
                let _ = GetClientRect(hwnd, &mut rc);
                let _ = windows::Win32::Graphics::Gdi::ScreenToClient(hwnd, &mut pt);
                let hover = if in_rect(&pt, SAVE) {
                    2
                } else if in_rect(&pt, CANCEL) {
                    1
                } else {
                    0
                };
                if s.hover != hover {
                    s.hover = hover;
                    let _ = InvalidateRect(hwnd, None, false);
                }
            }
            track_leave(hwnd);
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            if let Some(s) = state(hwnd) {
                if s.hover != 0 {
                    s.hover = 0;
                    let _ = InvalidateRect(hwnd, None, false);
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            if state(hwnd).is_some() {
                let mut pt = POINT::default();
                let _ = windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut pt);
                let _ = windows::Win32::Graphics::Gdi::ScreenToClient(hwnd, &mut pt);
                if in_rect(&pt, SAVE) {
                    finish(hwnd, true);
                } else if in_rect(&pt, CANCEL) {
                    finish(hwnd, false);
                } else if let Some(s) = state(hwnd) {
                    let _ = SetFocus(s.edit);
                }
            }
            LRESULT(0)
        }
        WM_ACTIVATE => {
            if wp.0 & 0xFFFF != 0 {
                if let Some(s) = state(hwnd) {
                    let _ = SetFocus(s.edit);
                }
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            finish(hwnd, false);
            LRESULT(0)
        }
        WM_DESTROY => {
            let p = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Prompt;
            if !p.is_null() {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                let st = Box::from_raw(p);
                let _ = DeleteObject(windows::Win32::Graphics::Gdi::HGDIOBJ(st.font.0));
                let _ = DeleteObject(windows::Win32::Graphics::Gdi::HGDIOBJ(st.brush.0));
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

fn in_rect(p: &POINT, r: (i32, i32, i32, i32)) -> bool {
    p.x >= r.0 && p.x < r.2 && p.y >= r.1 && p.y < r.3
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

fn paint(hwnd: HWND) {
    let st = match state(hwnd) {
        Some(s) => s,
        None => return,
    };
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let hdc = BeginPaint(hwnd, &mut ps);
        let mut rc = RECT::default();
        let _ = GetClientRect(hwnd, &mut rc);

        render::fill(hdc, &rc, render::rgb(32, 32, 38));
        edge(hdc, &rc, render::rgb(56, 56, 68));

        // Title.
        let mut t = RECT {
            left: 22,
            top: 16,
            right: rc.right - 22,
            bottom: 44,
        };
        let f = render::font(17, 600, "Segoe UI", 0);
        with_font(hdc, f, || {
            render::text_in(
                hdc,
                &st.title,
                &mut t,
                render::rgb(232, 232, 240),
                windows::Win32::Graphics::Gdi::DRAW_TEXT_FORMAT(0),
            );
        });

        // Field plate behind the EDIT control.
        let plate = RECT {
            left: 22,
            top: 52,
            right: rc.right - 22,
            bottom: 90,
        };
        render::round_fill(hdc, &plate, 8, render::rgb(44, 44, 52));

        // Error note or hint line.
        let (msg, color) = if st.note.is_empty() {
            ("Enter to save · Esc to cancel", render::rgb(132, 132, 146))
        } else {
            (st.note.as_str(), render::rgb(232, 140, 140))
        };
        let mut nr = RECT {
            left: 22,
            top: 96,
            right: rc.right - 22,
            bottom: 114,
        };
        let f = render::font(12, 400, "Segoe UI", 0);
        with_font(hdc, f, || {
            render::text_in(
                hdc,
                msg,
                &mut nr,
                color,
                windows::Win32::Graphics::Gdi::DRAW_TEXT_FORMAT(0),
            );
        });

        button(hdc, CANCEL, "Cancel", st.hover == 1, false);
        button(hdc, SAVE, "Save", st.hover == 2, true);

        let _ = EndPaint(hwnd, &ps);
    }
}

fn edge(hdc: HDC, rc: &RECT, c: COLORREF) {
    let top = RECT {
        bottom: rc.top + 1,
        ..*rc
    };
    let bottom = RECT {
        top: rc.bottom - 1,
        ..*rc
    };
    let left = RECT {
        right: rc.left + 1,
        ..*rc
    };
    let right = RECT {
        left: rc.right - 1,
        ..*rc
    };
    render::fill(hdc, &top, c);
    render::fill(hdc, &bottom, c);
    render::fill(hdc, &left, c);
    render::fill(hdc, &right, c);
}

fn button(hdc: HDC, r: (i32, i32, i32, i32), text: &str, hovered: bool, accent: bool) {
    let rc = RECT {
        left: r.0,
        top: r.1,
        right: r.2,
        bottom: r.3,
    };
    let (bg, fg) = if accent {
        if hovered {
            (render::rgb(146, 132, 255), render::rgb(255, 255, 255))
        } else {
            (render::rgb(124, 108, 240), render::rgb(255, 255, 255))
        }
    } else if hovered {
        (render::rgb(66, 66, 78), render::rgb(232, 232, 240))
    } else {
        (render::rgb(50, 50, 60), render::rgb(214, 214, 224))
    };
    render::round_fill(hdc, &rc, 8, bg);

    let mut label = RECT {
        top: rc.top + 7,
        ..rc
    };
    let f = render::font(13, 500, "Segoe UI", 0);
    with_font(hdc, f, || {
        render::text_in(
            hdc,
            text,
            &mut label,
            fg,
            windows::Win32::Graphics::Gdi::DT_CENTER | windows::Win32::Graphics::Gdi::DT_SINGLELINE,
        );
    });
}
