//! Modal group editor: name, collapsed-tab opacity and tab colour.
//!
//! Plain GDI on a popup window plus one `EDIT` control; the slider and the
//! colour swatches are drawn and hit-tested by hand. Like `prompt::ask`, this
//! runs a nested message loop, so callers must not hold the `App` borrow.

use std::cell::{Cell, RefCell};
use std::mem::transmute;

use windows::core::w;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateSolidBrush, DeleteObject, EndPaint, GetMonitorInfoW, InvalidateRect,
    MonitorFromPoint, ScreenToClient, SetBkColor, SetTextColor, HBRUSH, HDC, MONITORINFO,
    MONITOR_DEFAULTTONEAREST, PAINTSTRUCT,
};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, SetFocus, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_ESCAPE,
    VK_RETURN,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallWindowProcW, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
    GetClientRect, GetCursorPos, GetMessageW, GetParent, GetWindowLongPtrW, GetWindowTextW,
    PostQuitMessage, SendMessageW, SetForegroundWindow, SetWindowLongPtrW, SetWindowTextW,
    ShowWindow, TranslateMessage, GWLP_USERDATA, GWLP_WNDPROC, HMENU, MSG, SW_SHOW,
    WINDOW_EX_STYLE, WINDOW_STYLE, WM_ACTIVATE, WM_CAPTURECHANGED, WM_CLOSE, WM_CTLCOLOREDIT,
    WM_DESTROY, WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_PAINT,
    WM_QUIT, WM_SETFONT, WNDPROC, WS_CHILD, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP, WS_TABSTOP,
    WS_VISIBLE,
};

use crate::config::{MAX_OPACITY, MIN_OPACITY};
use crate::render::{self, with_font};

const W: i32 = 470;
const H: i32 = 336;

const NAME_PLATE: (i32, i32, i32, i32) = (22, 50, 448, 88);
const EDIT_BOX: (i32, i32, i32, i32) = (30, 56, 440, 82);

const TRACK: (i32, i32, i32, i32) = (22, 148, 448, 156);

const SWATCH_Y: i32 = 192;
const SWATCH: i32 = 24;
const SWATCH_STEP: i32 = 34;
const SWATCHES: usize = 8;
const AUTO_BTN: (i32, i32, i32, i32) = (300, 190, 448, 218);

const CANCEL: (i32, i32, i32, i32) = (286, 282, 362, 314);
const SAVE: (i32, i32, i32, i32) = (372, 282, 448, 314);

/// Preset tab colours, `0xRRGGBB`.
pub const PALETTE: [u32; SWATCHES] = [
    0x7C6CF0, // violet
    0x5B8DEF, // blue
    0x39B8A0, // teal
    0x6FBF4A, // green
    0xE8B23D, // amber
    0xE8794A, // orange
    0xE85A7A, // pink
    0xA78BFA, // lavender
];

type Proc = unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT;

/// Current settings shown by the editor and returned when it is saved.
#[derive(Clone, Debug)]
pub struct Values {
    pub name: String,
    pub opacity: u8,
    pub color: Option<COLORREF>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Hit {
    None,
    Cancel,
    Save,
    Slider,
    Swatch(usize),
    Auto,
}

thread_local! {
    static OUT: RefCell<Option<Values>> = const { RefCell::new(None) };
    static DONE: Cell<bool> = const { Cell::new(false) };
}

struct Edit {
    edit: HWND,
    font: windows::Win32::Graphics::Gdi::HFONT,
    brush: HBRUSH,
    title: String,
    note: String,
    opacity: u8,
    color: Option<COLORREF>,
    /// Colour the slot palette gives the group, previewed by "Automatic".
    auto: COLORREF,
    hover: Hit,
    dragging: bool,
    old_edit_proc: WNDPROC,
}

fn state(hwnd: HWND) -> Option<&'static mut Edit> {
    let p = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut Edit;
    if p.is_null() {
        None
    } else {
        Some(unsafe { &mut *p })
    }
}

/// Show the editor. Returns `None` when the user cancels.
pub fn ask(title: &str, values: &Values, auto: COLORREF, note: Option<&str>) -> Option<Values> {
    unsafe {
        DONE.with(|d| d.set(false));
        OUT.with(|o| *o.borrow_mut() = None);

        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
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
            w!("FoldersEdit"),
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
            EDIT_BOX.0,
            EDIT_BOX.1,
            EDIT_BOX.2 - EDIT_BOX.0,
            EDIT_BOX.3 - EDIT_BOX.1,
            win,
            HMENU(1 as *mut core::ffi::c_void),
            crate::instance(),
            None,
        )
        .ok()?;

        let st = Box::into_raw(Box::new(Edit {
            edit,
            font,
            brush,
            title: title.to_string(),
            note: note.unwrap_or("").to_string(),
            opacity: values.opacity.clamp(MIN_OPACITY, MAX_OPACITY),
            color: values.color,
            auto,
            hover: Hit::None,
            dragging: false,
            old_edit_proc: None,
        }));
        SetWindowLongPtrW(win, GWLP_USERDATA, st as isize);

        let prev = SetWindowLongPtrW(edit, GWLP_WNDPROC, transmute::<Proc, isize>(edit_proc));
        (*st).old_edit_proc = transmute::<isize, WNDPROC>(prev);

        let name_w = crate::util::wide_str(&values.name);
        let _ = SetWindowTextW(edit, windows::core::PCWSTR(name_w.as_ptr()));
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
            let _ = DestroyWindow(win);
        }
        OUT.with(|o| o.borrow_mut().take())
    }
}

unsafe fn finish(win: HWND, ok: bool) {
    if ok {
        if let Some(s) = state(win) {
            let name = read_text(s.edit);
            OUT.with(|o| {
                *o.borrow_mut() = Some(Values {
                    name,
                    opacity: s.opacity,
                    color: s.color,
                });
            });
        }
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

fn swatch_color(i: usize) -> COLORREF {
    let v = PALETTE[i % PALETTE.len()];
    render::rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

/// Effective colour: the explicit one, or what the slot palette gives.
fn effective(s: &Edit) -> COLORREF {
    s.color.unwrap_or(s.auto)
}

fn knob_x(pct: u8) -> i32 {
    let span = (TRACK.2 - TRACK.0) as i32;
    let range = (MAX_OPACITY - MIN_OPACITY) as i32;
    let v = (pct.clamp(MIN_OPACITY, MAX_OPACITY) - MIN_OPACITY) as i32;
    TRACK.0 + v * span / range
}

fn opacity_at(x: i32) -> u8 {
    let span = (TRACK.2 - TRACK.0) as i32;
    let range = (MAX_OPACITY - MIN_OPACITY) as i32;
    let v = (x - TRACK.0).clamp(0, span) * range / span;
    (MIN_OPACITY as i32 + v) as u8
}

fn in_rect(p: &POINT, r: (i32, i32, i32, i32)) -> bool {
    p.x >= r.0 && p.x < r.2 && p.y >= r.1 && p.y < r.3
}

fn hit_test(p: POINT) -> Hit {
    if in_rect(&p, SAVE) {
        return Hit::Save;
    }
    if in_rect(&p, CANCEL) {
        return Hit::Cancel;
    }
    if in_rect(&p, (TRACK.0 - 8, TRACK.1 - 10, TRACK.2 + 8, TRACK.3 + 10)) {
        return Hit::Slider;
    }
    if in_rect(&p, AUTO_BTN) {
        return Hit::Auto;
    }
    for i in 0..SWATCHES {
        let x = 22 + i as i32 * SWATCH_STEP;
        if in_rect(
            &p,
            (x - 3, SWATCH_Y - 3, x + SWATCH + 3, SWATCH_Y + SWATCH + 3),
        ) {
            return Hit::Swatch(i);
        }
    }
    Hit::None
}

fn cursor_pos(hwnd: HWND) -> POINT {
    let mut pt = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut pt);
        let _ = ScreenToClient(hwnd, &mut pt);
    }
    pt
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
                let pt = cursor_pos(hwnd);
                if s.dragging {
                    let pct = opacity_at(pt.x);
                    if pct != s.opacity {
                        s.opacity = pct;
                        let _ = InvalidateRect(hwnd, None, false);
                    }
                } else {
                    let hover = hit_test(pt);
                    if s.hover != hover {
                        s.hover = hover;
                        let _ = InvalidateRect(hwnd, None, false);
                    }
                }
            }
            track_leave(hwnd);
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            if let Some(s) = state(hwnd) {
                if s.hover != Hit::None {
                    s.hover = Hit::None;
                    let _ = InvalidateRect(hwnd, None, false);
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            if state(hwnd).is_some() {
                let pt = cursor_pos(hwnd);
                match hit_test(pt) {
                    Hit::Slider => {
                        if let Some(s) = state(hwnd) {
                            s.dragging = true;
                            s.opacity = opacity_at(pt.x);
                        }
                        SetCapture(hwnd);
                        let _ = InvalidateRect(hwnd, None, false);
                    }
                    Hit::Swatch(i) => {
                        if let Some(s) = state(hwnd) {
                            s.color = Some(swatch_color(i));
                        }
                        let _ = InvalidateRect(hwnd, None, false);
                    }
                    Hit::Auto => {
                        if let Some(s) = state(hwnd) {
                            s.color = None;
                        }
                        let _ = InvalidateRect(hwnd, None, false);
                    }
                    _ => {}
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            if state(hwnd).is_some() {
                let dragging = state(hwnd).map(|s| s.dragging).unwrap_or(false);
                if dragging {
                    if let Some(s) = state(hwnd) {
                        s.dragging = false;
                    }
                    let _ = ReleaseCapture();
                } else if hit_test(cursor_pos(hwnd)) == Hit::Save {
                    finish(hwnd, true);
                } else if hit_test(cursor_pos(hwnd)) == Hit::Cancel {
                    finish(hwnd, false);
                }
            }
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            if let Some(s) = state(hwnd) {
                s.dragging = false;
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            let vk = wp.0 as u16;
            if vk == VK_RETURN.0 && state(hwnd).is_some() {
                finish(hwnd, true);
            } else if vk == VK_ESCAPE.0 && state(hwnd).is_some() {
                finish(hwnd, false);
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
            let p = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Edit;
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
            top: 14,
            right: rc.right - 22,
            bottom: 44,
        };
        let f = render::font(17, 600, "Segoe UI", 0);
        with_font(hdc, f, || {
            render::text_in(hdc, &st.title, &mut t, render::rgb(232, 232, 240), flags());
        });

        // Name field.
        let plate = rect(NAME_PLATE);
        render::round_fill(hdc, &plate, 8, render::rgb(44, 44, 52));

        // Error note or hint line.
        let (msg, color) = if st.note.is_empty() {
            ("Enter to save · Esc to cancel", render::rgb(132, 132, 146))
        } else {
            (st.note.as_str(), render::rgb(232, 140, 140))
        };
        let mut nr = RECT {
            left: 22,
            top: 92,
            right: rc.right - 22,
            bottom: 112,
        };
        let f = render::font(12, 400, "Segoe UI", 0);
        with_font(hdc, f, || {
            render::text_in(hdc, msg, &mut nr, color, flags());
        });

        // Opacity row.
        let accent = effective(st);
        label(hdc, "Collapsed opacity", 22, 118, 300);
        let value = format!("{}%", st.opacity);
        let mut vr = RECT {
            left: 300,
            top: 118,
            right: 448,
            bottom: 136,
        };
        let f = render::font(12, 600, "Segoe UI", 0);
        with_font(hdc, f, || {
            render::text_in(
                hdc,
                &value,
                &mut vr,
                render::rgb(200, 200, 214),
                flags() | windows::Win32::Graphics::Gdi::DT_RIGHT,
            );
        });

        // Slider: track, filled part, knob.
        let track = rect((TRACK.0, TRACK.1 - 2, TRACK.2, TRACK.3 + 2));
        render::round_fill(hdc, &track, 4, render::rgb(56, 56, 68));
        let kx = knob_x(st.opacity);
        let filled = rect((TRACK.0, TRACK.1 - 2, kx, TRACK.3 + 2));
        if filled.right > filled.left {
            render::round_fill(hdc, &filled, 4, accent);
        }
        let knob = rect((kx - 7, TRACK.1 - 9, kx + 7, TRACK.3 + 9));
        render::round_fill(hdc, &knob, 7, render::rgb(236, 236, 244));
        let inner = rect((kx - 5, TRACK.1 - 7, kx + 5, TRACK.3 + 7));
        render::round_fill(hdc, &inner, 5, accent);

        // Colour row: label, current colour chip, swatches, "Automatic".
        label(hdc, "Tab colour", 22, 168, 300);
        let chip = rect((410, 169, 446, 187));
        render::round_fill(hdc, &chip, 5, accent);
        let chip_edge = rect((410, 169, 446, 170));
        render::fill(hdc, &chip_edge, render::rgb(120, 120, 136));

        for i in 0..SWATCHES {
            let x = 22 + i as i32 * SWATCH_STEP;
            let c = swatch_color(i);
            let selected = st.color.is_some() && st.color == Some(c);
            if selected {
                let ring = rect((x - 3, SWATCH_Y - 3, x + SWATCH + 3, SWATCH_Y + SWATCH + 3));
                render::round_fill(hdc, &ring, 9, render::rgb(236, 236, 244));
            }
            let sw = rect((x, SWATCH_Y, x + SWATCH, SWATCH_Y + SWATCH));
            render::round_fill(hdc, &sw, 7, c);
        }

        let auto_sel = st.color.is_none();
        let auto_hot = st.hover == Hit::Auto;
        let auto_rc = rect(AUTO_BTN);
        let (abg, afg) = if auto_sel {
            (render::rgb(62, 58, 88), render::rgb(226, 220, 255))
        } else if auto_hot {
            (render::rgb(66, 66, 78), render::rgb(232, 232, 240))
        } else {
            (render::rgb(46, 46, 56), render::rgb(196, 196, 210))
        };
        render::round_fill(hdc, &auto_rc, 8, abg);
        if auto_sel {
            let bar = rect((AUTO_BTN.0, AUTO_BTN.1 + 4, AUTO_BTN.0 + 5, AUTO_BTN.3 - 4));
            render::fill(hdc, &bar, st.auto);
        }
        let mut alabel = auto_rc;
        alabel.top += 6;
        let f = render::font(12, 500, "Segoe UI", 0);
        with_font(hdc, f, || {
            render::text_in(
                hdc,
                "Automatic",
                &mut alabel,
                afg,
                flags() | windows::Win32::Graphics::Gdi::DT_CENTER,
            );
        });

        button(hdc, CANCEL, "Cancel", st.hover == Hit::Cancel, false);
        button(hdc, SAVE, "Save", st.hover == Hit::Save, true);

        let _ = EndPaint(hwnd, &ps);
    }
}

fn flags() -> windows::Win32::Graphics::Gdi::DRAW_TEXT_FORMAT {
    windows::Win32::Graphics::Gdi::DRAW_TEXT_FORMAT(0)
}

fn rect(r: (i32, i32, i32, i32)) -> RECT {
    RECT {
        left: r.0,
        top: r.1,
        right: r.2,
        bottom: r.3,
    }
}

fn label(hdc: HDC, text: &str, left: i32, top: i32, right: i32) {
    let mut r = RECT {
        left,
        top,
        right,
        bottom: top + 18,
    };
    let f = render::font(12, 500, "Segoe UI", 0);
    with_font(hdc, f, || {
        render::text_in(hdc, text, &mut r, render::rgb(154, 154, 170), flags());
    });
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
    let rc = rect(r);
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

    let mut label_rc = RECT {
        top: rc.top + 7,
        ..rc
    };
    let f = render::font(13, 500, "Segoe UI", 0);
    with_font(hdc, f, || {
        render::text_in(
            hdc,
            text,
            &mut label_rc,
            fg,
            windows::Win32::Graphics::Gdi::DT_CENTER | windows::Win32::Graphics::Gdi::DT_SINGLELINE,
        );
    });
}
