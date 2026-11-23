//! Tiny modal dialogs in the app's own style: the one-line text prompt used by
//! "New group" and "Edit", plus the confirmation and alert shown around
//! deleting a group. The Windows dialog templates are not worth the trouble
//! here: a dark popup, a few hand-drawn buttons and a nested message loop.
//!
//! Every entry point runs that loop, so callers must not hold the `App` borrow
//! while a dialog is open.

use std::cell::{Cell, RefCell};
use std::mem::transmute;

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateSolidBrush, DeleteObject, EndPaint, InvalidateRect, ScreenToClient,
    SetBkColor, SetMapMode, SetTextColor, SetViewportExtEx, SetWindowExtEx, DT_CENTER,
    DT_END_ELLIPSIS, DT_SINGLELINE, DT_WORDBREAK, HBRUSH, HDC, HFONT, MM_ANISOTROPIC, PAINTSTRUCT,
};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SetFocus, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_ESCAPE, VK_RETURN,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallWindowProcW, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
    GetClientRect, GetCursorPos, GetMessageW, GetParent, GetWindowLongPtrW, GetWindowTextW,
    PostQuitMessage, SendMessageW, SetForegroundWindow, SetWindowLongPtrW, SetWindowTextW,
    ShowWindow, TranslateMessage, GWLP_USERDATA, GWLP_WNDPROC, HMENU, MSG, SW_SHOW,
    WINDOW_EX_STYLE, WINDOW_STYLE, WM_ACTIVATE, WM_CLOSE, WM_CTLCOLOREDIT, WM_DESTROY,
    WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_PAINT, WM_QUIT, WM_SETFONT, WNDPROC,
    WS_CHILD, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP, WS_TABSTOP, WS_VISIBLE,
};

use crate::config::Scale;
use crate::render::{self, with_font};

const W: i32 = 430;
const TEXT_H: i32 = 186;
const CONFIRM_H: i32 = 252;
const EDIT_H: i32 = 26;

/// Both layouts put their buttons on the bottom edge, so one hit test serves
/// the text prompt and the confirmation.
fn cancel_rect(h: i32) -> (i32, i32, i32, i32) {
    (232, h - 54, 314, h - 22)
}

fn action_rect(h: i32) -> (i32, i32, i32, i32) {
    (326, h - 54, 408, h - 22)
}

type Proc = unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT;

thread_local! {
    static OUT: RefCell<Option<String>> = const { RefCell::new(None) };
    /// 0 = nothing chosen yet, 1 = cancel, 2 = the action button.
    static CHOICE: Cell<u8> = const { Cell::new(0) };
    static DONE: Cell<bool> = const { Cell::new(false) };
}

struct Dialog {
    edit: HWND,
    font: HFONT,
    brush: HBRUSH,
    /// Density of the display the dialog opened on; the layout is logical.
    scale: Scale,
    title: String,
    /// Hint line for the text prompt; the consequence text for a confirmation.
    body: String,
    action: String,
    hover: u8, // 0 none, 1 cancel, 2 action
    old_edit_proc: WNDPROC,
    /// The action destroys something: paint its button red.
    danger: bool,
    /// One button only, with nothing to cancel.
    single: bool,
}

fn state(hwnd: HWND) -> Option<&'static mut Dialog> {
    let p = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut Dialog;
    if p.is_null() {
        None
    } else {
        Some(unsafe { &mut *p })
    }
}

/// Ask for one line of text. Returns `None` when the user cancels.
pub fn ask(title: &str, initial: &str, note: Option<&str>) -> Option<String> {
    match open(
        title,
        note.unwrap_or(""),
        "Save",
        false,
        false,
        Some(initial),
    ) {
        Some(2) => OUT.with(|o| o.borrow_mut().take()),
        _ => None,
    }
}

/// Ask before something irreversible. True only when the action was chosen.
pub fn confirm(title: &str, body: &str, action: &str) -> bool {
    open(title, body, action, true, false, None) == Some(2)
}

/// Report a failure with a single "OK" button.
pub fn alert(title: &str, body: &str) {
    let _ = open(title, body, "OK", false, true, None);
}

/// Create the popup, run its loop and return the button that closed it:
/// `Some(2)` action, `Some(1)` cancel, `None` when the loop was interrupted
/// (quit). A text prompt passes `initial`, which also adds the `EDIT` control
/// and makes the window shorter.
fn open(
    title: &str,
    body: &str,
    action: &str,
    danger: bool,
    single: bool,
    initial: Option<&str>,
) -> Option<u8> {
    unsafe {
        DONE.with(|d| d.set(false));
        CHOICE.with(|c| c.set(0));
        OUT.with(|o| *o.borrow_mut() = None);

        let height = if initial.is_some() { TEXT_H } else { CONFIRM_H };

        // Centre on the monitor the cursor is on.
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let mon = crate::config::monitor_at(pt);
        let wa = mon.work;
        let scale = mon.scale();
        let (w, h) = (scale.px(W), scale.px(height));
        let x = wa.left + (wa.right - wa.left - w) / 2;
        let y = wa.top + (wa.bottom - wa.top - h) / 2;

        let win = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            w!("FoldersPrompt"),
            w!("Folders"),
            WS_POPUP,
            x,
            y,
            w,
            h,
            HWND::default(),
            HMENU::default(),
            crate::instance(),
            None,
        )
        .ok()?;

        let font = render::font(scale.px(14), 400, "Segoe UI", 0);
        let brush = CreateSolidBrush(render::rgb(44, 44, 52));

        let mut edit = HWND::default();
        if initial.is_some() {
            edit = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("EDIT"),
                w!(""),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(0x0080), // ES_AUTOHSCROLL
                scale.px(30),
                scale.px(58),
                scale.px(W - 60),
                scale.px(EDIT_H),
                win,
                HMENU(1 as *mut core::ffi::c_void),
                crate::instance(),
                None,
            )
            .ok()?;
        }

        let st = Box::into_raw(Box::new(Dialog {
            edit,
            font,
            brush,
            scale,
            title: title.to_string(),
            body: body.to_string(),
            action: action.to_string(),
            hover: 0,
            old_edit_proc: None,
            danger,
            single,
        }));
        SetWindowLongPtrW(win, GWLP_USERDATA, st as isize);

        if !edit.is_invalid() {
            let prev = SetWindowLongPtrW(edit, GWLP_WNDPROC, transmute::<Proc, isize>(edit_proc));
            (*st).old_edit_proc = transmute::<isize, WNDPROC>(prev);
            if let Some(initial) = initial {
                let text = crate::util::wide_str(initial);
                let _ = SetWindowTextW(edit, PCWSTR(text.as_ptr()));
            }
            SendMessageW(edit, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));
            SendMessageW(edit, 0x00B1, WPARAM(0), LPARAM(-1)); // EM_SETSEL: select all
        }

        let _ = ShowWindow(win, SW_SHOW);
        let _ = SetForegroundWindow(win);
        let _ = SetFocus(if edit.is_invalid() { win } else { edit });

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
        match CHOICE.with(|c| c.get()) {
            0 => None,
            n => Some(n),
        }
    }
}

unsafe fn finish(win: HWND, choice: u8) {
    if choice == 2 {
        if let Some(s) = state(win) {
            if !s.edit.is_invalid() {
                OUT.with(|o| *o.borrow_mut() = Some(read_text(s.edit)));
            }
        }
    }
    CHOICE.with(|c| c.set(choice));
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
            finish(parent, 2);
            return LRESULT(0);
        }
        if vk == VK_ESCAPE.0 {
            finish(parent, 1);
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
                let _ = GetCursorPos(&mut pt);
                let _ = ScreenToClient(hwnd, &mut pt);
                to_logical(&mut pt, s.scale);
                let h = logical_height(hwnd, s.scale);
                let hover = if in_rect(&pt, action_rect(h)) {
                    2
                } else if !s.single && in_rect(&pt, cancel_rect(h)) {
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
            if let Some(s) = state(hwnd) {
                let mut pt = POINT::default();
                let _ = GetCursorPos(&mut pt);
                let _ = ScreenToClient(hwnd, &mut pt);
                to_logical(&mut pt, s.scale);
                let h = logical_height(hwnd, s.scale);
                if in_rect(&pt, action_rect(h)) {
                    finish(hwnd, 2);
                } else if !s.single && in_rect(&pt, cancel_rect(h)) {
                    finish(hwnd, 1);
                } else {
                    let _ = SetFocus(if s.edit.is_invalid() { hwnd } else { s.edit });
                }
            }
            LRESULT(0)
        }
        WM_ACTIVATE => {
            if wp.0 & 0xFFFF != 0 {
                if let Some(s) = state(hwnd) {
                    let _ = SetFocus(if s.edit.is_invalid() { hwnd } else { s.edit });
                }
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            // The text prompt's EDIT eats these; a confirmation has nowhere to
            // type, and Enter must not trigger the destructive button.
            if state(hwnd).map(|s| s.edit.is_invalid()).unwrap_or(false) {
                let vk = wp.0 as u16;
                if vk == VK_ESCAPE.0 || vk == VK_RETURN.0 {
                    finish(hwnd, 1);
                    return LRESULT(0);
                }
            }
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_CLOSE => {
            finish(hwnd, 1);
            LRESULT(0)
        }
        WM_DESTROY => {
            let p = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Dialog;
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

/// Client coordinates to the dialog's logical (96-dpi) layout units.
fn to_logical(p: &mut POINT, scale: Scale) {
    let k = scale.f(1.0);
    p.x = (p.x as f32 / k).round() as i32;
    p.y = (p.y as f32 / k).round() as i32;
}

fn logical_height(hwnd: HWND, scale: Scale) -> i32 {
    let mut rc = RECT::default();
    unsafe {
        let _ = GetClientRect(hwnd, &mut rc);
    }
    (rc.bottom as f32 / scale.f(1.0)).round() as i32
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
        let mut client = RECT::default();
        let _ = GetClientRect(hwnd, &mut client);
        let logical_h = (client.bottom as f32 / st.scale.f(1.0)).round() as i32;
        let _ = SetMapMode(hdc, MM_ANISOTROPIC);
        let _ = SetWindowExtEx(hdc, W, logical_h, None);
        let _ = SetViewportExtEx(hdc, client.right.max(1), client.bottom.max(1), None);
        let rc = RECT {
            left: 0,
            top: 0,
            right: W,
            bottom: logical_h,
        };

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
                DT_SINGLELINE | DT_END_ELLIPSIS,
            );
        });

        if st.edit.is_invalid() {
            // Confirmation: the consequence, then the exact folder path.
            let mut body = RECT {
                left: 22,
                top: 56,
                right: rc.right - 22,
                bottom: rc.bottom - 66,
            };
            let f = render::font(13, 400, "Segoe UI", 0);
            with_font(hdc, f, || {
                render::text_in(
                    hdc,
                    &st.body,
                    &mut body,
                    render::rgb(198, 198, 210),
                    DT_WORDBREAK,
                );
            });
        } else {
            // Field plate behind the EDIT control.
            let plate = RECT {
                left: 22,
                top: 52,
                right: rc.right - 22,
                bottom: 90,
            };
            render::round_fill(hdc, &plate, 8, render::rgb(44, 44, 52));

            // Error note or hint line.
            let (msg, color) = if st.body.is_empty() {
                ("Enter to save · Esc to cancel", render::rgb(132, 132, 146))
            } else {
                (st.body.as_str(), render::rgb(232, 140, 140))
            };
            let mut nr = RECT {
                left: 22,
                top: 96,
                right: rc.right - 22,
                bottom: 114,
            };
            let f = render::font(12, 400, "Segoe UI", 0);
            with_font(hdc, f, || {
                render::text_in(hdc, msg, &mut nr, color, DT_SINGLELINE);
            });
        }

        if st.single {
            button(
                hdc,
                action_rect(rc.bottom),
                &st.action,
                st.hover == 2,
                Tone::Accent,
            );
        } else {
            let tone = if st.danger {
                Tone::Danger
            } else {
                Tone::Accent
            };
            button(
                hdc,
                cancel_rect(rc.bottom),
                "Cancel",
                st.hover == 1,
                Tone::Plain,
            );
            button(hdc, action_rect(rc.bottom), &st.action, st.hover == 2, tone);
        }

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

#[derive(Clone, Copy)]
enum Tone {
    Plain,
    /// The dialog's primary action ("Save", "OK").
    Accent,
    /// The action destroys something ("Delete").
    Danger,
}

fn button(hdc: HDC, r: (i32, i32, i32, i32), text: &str, hovered: bool, tone: Tone) {
    let rc = RECT {
        left: r.0,
        top: r.1,
        right: r.2,
        bottom: r.3,
    };
    let (bg, fg) = match (tone, hovered) {
        (Tone::Danger, true) => (render::rgb(206, 76, 76), render::rgb(255, 255, 255)),
        (Tone::Danger, false) => (render::rgb(176, 56, 56), render::rgb(255, 255, 255)),
        (Tone::Accent, true) => (render::rgb(146, 132, 255), render::rgb(255, 255, 255)),
        (Tone::Accent, false) => (render::rgb(124, 108, 240), render::rgb(255, 255, 255)),
        (Tone::Plain, true) => (render::rgb(66, 66, 78), render::rgb(232, 232, 240)),
        (Tone::Plain, false) => (render::rgb(50, 50, 60), render::rgb(214, 214, 224)),
    };
    render::round_fill(hdc, &rc, 8, bg);

    let mut label = RECT {
        top: rc.top + 7,
        ..rc
    };
    let f = render::font(13, 500, "Segoe UI", 0);
    with_font(hdc, f, || {
        render::text_in(hdc, text, &mut label, fg, DT_CENTER | DT_SINGLELINE);
    });
}
