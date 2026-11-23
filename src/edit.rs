//! Modal group editor: name, collapsed opacity, colour and tab typography.
//!
//! Plain GDI on a popup window plus one `EDIT` control; the sliders, chips and
//! colour swatches are drawn and hit-tested by hand, and the preview draws the
//! real tab face so what you pick is what you get. Like `prompt::ask`, this runs
//! a nested message loop, so callers must not hold the `App` borrow.

use std::cell::{Cell, RefCell};
use std::mem::transmute;

use windows::core::w;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BeginPath, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateSolidBrush,
    DeleteDC, DeleteObject, EndPaint, EndPath, InvalidateRect, RestoreDC, RoundRect, SaveDC,
    ScreenToClient, SelectClipPath, SelectObject, SetBkColor, SetMapMode, SetTextColor,
    SetViewportExtEx, SetWindowExtEx, DT_CENTER, DT_SINGLELINE, HBRUSH, HDC, HGDIOBJ,
    MM_ANISOTROPIC, MM_TEXT, PAINTSTRUCT, RGN_AND, SRCCOPY,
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
    WM_QUIT, WM_SETFONT, WNDPROC, WS_CHILD, WS_CLIPCHILDREN, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_POPUP, WS_TABSTOP, WS_VISIBLE,
};

use crate::config::{
    Align, Scale, Shape, TabStyle, FONTS, MAX_FONT, MAX_OPACITY, MIN_FONT, MIN_OPACITY,
};
use crate::render::{self, with_font};
use crate::tab::{self, Bar};

const W: i32 = 520;
const H: i32 = 560;

const NAME_PLATE: (i32, i32, i32, i32) = (22, 64, 248, 100);
const EDIT_BOX: (i32, i32, i32, i32) = (30, 70, 240, 94);
const NOTE_TOP: i32 = 104;

const TRACK: (i32, i32, i32, i32) = (22, 162, 248, 170);
const TRACK2: (i32, i32, i32, i32) = (272, 368, 498, 376);

const SWATCH_X0: i32 = 22;
const SWATCH_Y: i32 = 210;
const SWATCH_ROW: i32 = 34;
const SWATCH: i32 = 24;
const SWATCH_STEP: i32 = 30;
const SWATCHES: usize = 8;
const AUTO_BTN: (i32, i32, i32, i32) = (22, 278, 248, 306);
const COLOR_CHIP: (i32, i32, i32, i32) = (214, 188, 248, 206);

const PREVIEW_BOX: (i32, i32, i32, i32) = (272, 44, 498, 194);
const PREV_H: (i32, i32, i32, i32) = (286, 64, 402, 102);
const PREV_V: (i32, i32, i32, i32) = (428, 64, 466, 180);

const SHAPE_Y: i32 = 218;
const FONT_Y: i32 = 270;
const FONT_Y2: i32 = 302;
const BOLD_BTN: (i32, i32, i32, i32) = (272, 396, 352, 422);
const ALIGN_Y: i32 = 446;

const CANCEL: (i32, i32, i32, i32) = (300, 508, 400, 540);
const SAVE: (i32, i32, i32, i32) = (408, 508, 498, 540);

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

const SHAPES: [(&str, Shape); 3] = [
    ("Square", Shape::Square),
    ("Rounded", Shape::Rounded),
    ("Pill", Shape::Pill),
];

const ALIGNS: [(&str, Align); 3] = [
    ("Start", Align::Start),
    ("Center", Align::Center),
    ("End", Align::End),
];

type Proc = unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT;

/// Current settings shown by the editor and returned when it is saved.
#[derive(Clone, Debug)]
pub struct Values {
    pub name: String,
    pub opacity: u8,
    pub color: Option<COLORREF>,
    pub style: TabStyle,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Hit {
    None,
    Cancel,
    Save,
    Opacity,
    Size,
    Swatch(usize),
    Auto,
    Shape(usize),
    Font(usize),
    Align(usize),
    Bold,
}

thread_local! {
    static OUT: RefCell<Option<Values>> = const { RefCell::new(None) };
    static DONE: Cell<bool> = const { Cell::new(false) };
}

struct Edit {
    edit: HWND,
    font: windows::Win32::Graphics::Gdi::HFONT,
    brush: HBRUSH,
    /// Density of the display the dialog opened on. The layout constants below
    /// are logical (96-dpi) units and are mapped to device pixels while painting.
    scale: Scale,
    title: String,
    note: String,
    opacity: u8,
    color: Option<COLORREF>,
    style: TabStyle,
    /// Colour the slot palette gives the group, previewed by "Automatic".
    auto: COLORREF,
    hover: Hit,
    drag: Option<Hit>,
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
        let mon = crate::config::monitor_at(pt);
        let wa = mon.work;
        let scale = mon.scale();
        let (w, h) = (scale.px(W), scale.px(H));
        let x = wa.left + (wa.right - wa.left - w) / 2;
        let y = wa.top + (wa.bottom - wa.top - h) / 2;

        let win = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            w!("FoldersEdit"),
            w!("Folders"),
            WS_POPUP | WS_CLIPCHILDREN,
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
        let edit = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("EDIT"),
            w!(""),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(0x0080), // ES_AUTOHSCROLL
            scale.px(EDIT_BOX.0),
            scale.px(EDIT_BOX.1),
            scale.px(EDIT_BOX.2 - EDIT_BOX.0),
            scale.px(EDIT_BOX.3 - EDIT_BOX.1),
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
            scale,
            title: title.to_string(),
            note: note.unwrap_or("").to_string(),
            opacity: values.opacity.clamp(MIN_OPACITY, MAX_OPACITY),
            color: values.color,
            style: values.style.clone().normalized(),
            auto,
            hover: Hit::None,
            drag: None,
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
                    style: s.style.clone(),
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

fn slider_x(track: (i32, i32, i32, i32), value: i32, min: i32, max: i32) -> i32 {
    let span = track.2 - track.0;
    let v = (value - min).clamp(0, max - min);
    track.0 + v * span / (max - min).max(1)
}

fn slider_value(track: (i32, i32, i32, i32), x: i32, min: i32, max: i32) -> i32 {
    let span = (track.2 - track.0).max(1);
    let v = (x - track.0).clamp(0, span);
    min + v * (max - min) / span
}

fn in_rect(p: &POINT, r: (i32, i32, i32, i32)) -> bool {
    p.x >= r.0 && p.x < r.2 && p.y >= r.1 && p.y < r.3
}

fn shape_rect(i: usize) -> (i32, i32, i32, i32) {
    let x = 272 + i as i32 * 78;
    (x, SHAPE_Y, x + 70, SHAPE_Y + 26)
}

fn font_rect(i: usize) -> (i32, i32, i32, i32) {
    let (x, y) = match i {
        0 => (272, FONT_Y),
        1 => (390, FONT_Y),
        2 => (272, FONT_Y2),
        _ => (390, FONT_Y2),
    };
    (x, y, x + 108, y + 26)
}

fn align_rect(i: usize) -> (i32, i32, i32, i32) {
    let x = 272 + i as i32 * 78;
    (x, ALIGN_Y, x + 70, ALIGN_Y + 26)
}

fn swatch_rect(i: usize) -> (i32, i32, i32, i32) {
    let x = SWATCH_X0 + (i as i32 % 4) * SWATCH_STEP;
    let y = SWATCH_Y + (i as i32 / 4) * SWATCH_ROW;
    (x, y, x + SWATCH, y + SWATCH)
}

fn hit_test(p: POINT) -> Hit {
    if in_rect(&p, SAVE) {
        return Hit::Save;
    }
    if in_rect(&p, CANCEL) {
        return Hit::Cancel;
    }
    if in_rect(&p, (TRACK.0 - 8, TRACK.1 - 10, TRACK.2 + 8, TRACK.3 + 10)) {
        return Hit::Opacity;
    }
    if in_rect(
        &p,
        (TRACK2.0 - 8, TRACK2.1 - 10, TRACK2.2 + 8, TRACK2.3 + 10),
    ) {
        return Hit::Size;
    }
    if in_rect(&p, AUTO_BTN) {
        return Hit::Auto;
    }
    if in_rect(&p, BOLD_BTN) {
        return Hit::Bold;
    }
    for i in 0..SWATCHES {
        let r = swatch_rect(i);
        if in_rect(&p, (r.0 - 3, r.1 - 3, r.2 + 3, r.3 + 3)) {
            return Hit::Swatch(i);
        }
    }
    for (i, _) in SHAPES.iter().enumerate() {
        if in_rect(&p, shape_rect(i)) {
            return Hit::Shape(i);
        }
    }
    for (i, _) in FONTS.iter().enumerate() {
        if in_rect(&p, font_rect(i)) {
            return Hit::Font(i);
        }
    }
    for (i, _) in ALIGNS.iter().enumerate() {
        if in_rect(&p, align_rect(i)) {
            return Hit::Align(i);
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
    // Hit tests are written in the dialog's logical coordinates; painting maps
    // them to physical pixels.
    if let Some(s) = state(hwnd) {
        let k = s.scale.f(1.0);
        pt.x = (pt.x as f32 / k).round() as i32;
        pt.y = (pt.y as f32 / k).round() as i32;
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
                if let Some(hit) = s.drag {
                    match hit {
                        Hit::Opacity => {
                            let v =
                                slider_value(TRACK, pt.x, MIN_OPACITY as i32, MAX_OPACITY as i32);
                            if v as u8 != s.opacity {
                                s.opacity = v as u8;
                                let _ = InvalidateRect(hwnd, None, false);
                            }
                        }
                        Hit::Size => {
                            let v = slider_value(TRACK2, pt.x, MIN_FONT, MAX_FONT);
                            if v != s.style.size {
                                s.style.size = v;
                                let _ = InvalidateRect(hwnd, None, false);
                            }
                        }
                        _ => {}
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
                let hit = hit_test(pt);
                if let Some(s) = state(hwnd) {
                    match hit {
                        Hit::Opacity => {
                            s.drag = Some(hit);
                            s.opacity =
                                slider_value(TRACK, pt.x, MIN_OPACITY as i32, MAX_OPACITY as i32)
                                    as u8;
                        }
                        Hit::Size => {
                            s.drag = Some(hit);
                            s.style.size = slider_value(TRACK2, pt.x, MIN_FONT, MAX_FONT);
                        }
                        Hit::Swatch(i) => s.color = Some(swatch_color(i)),
                        Hit::Auto => s.color = None,
                        Hit::Shape(i) => s.style.shape = SHAPES[i].1,
                        Hit::Font(i) => s.style.font = FONTS[i].to_string(),
                        Hit::Align(i) => s.style.align = ALIGNS[i].1,
                        Hit::Bold => s.style.bold = !s.style.bold,
                        _ => {}
                    }
                }
                if matches!(hit, Hit::Opacity | Hit::Size) {
                    SetCapture(hwnd);
                }
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            if state(hwnd).is_some() {
                let was_drag = state(hwnd).and_then(|s| s.drag.take()).is_some();
                if was_drag {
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
                s.drag = None;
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
        let dc = BeginPaint(hwnd, &mut ps);
        let mut client = RECT::default();
        let _ = GetClientRect(hwnd, &mut client);

        // Hover changes repaint the whole dialog, so compose the frame in an
        // off-screen bitmap and blit it once. Painting straight into the window
        // shows the background fill for a moment before the shapes land, and
        // that reads as flicker while the pointer moves.
        let mem = CreateCompatibleDC(dc);
        let bmp = CreateCompatibleBitmap(dc, client.right.max(1), client.bottom.max(1));
        let old_bmp = SelectObject(mem, HGDIOBJ(bmp.0));
        let hdc = mem;

        // The layout constants are 96-dpi units. Map the whole design space onto
        // the physical client rect once, so every shape, radius and font scales
        // with the display instead of each call site rounding separately.
        let _ = SetMapMode(hdc, MM_ANISOTROPIC);
        let _ = SetWindowExtEx(hdc, W, H, None);
        let _ = SetViewportExtEx(hdc, client.right.max(1), client.bottom.max(1), None);
        let rc = RECT {
            left: 0,
            top: 0,
            right: W,
            bottom: H,
        };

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

        label(hdc, "Name", 22, 44, 300);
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
            top: NOTE_TOP,
            right: rc.right - 22,
            bottom: NOTE_TOP + 20,
        };
        let f = render::font(12, 400, "Segoe UI", 0);
        with_font(hdc, f, || {
            render::text_in(hdc, msg, &mut nr, color, flags());
        });

        let accent = effective(st);

        // Opacity row.
        label(hdc, "Collapsed opacity", 22, 132, 300);
        let mut vr = RECT {
            left: 150,
            top: 132,
            right: 248,
            bottom: 150,
        };
        let value = format!("{}%", st.opacity);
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
        slider(
            hdc,
            TRACK,
            st.opacity as i32,
            MIN_OPACITY as i32,
            MAX_OPACITY as i32,
            accent,
        );

        // Colour row: label, current chip, two rows of swatches, "Automatic".
        label(hdc, "Tab colour", 22, 188, 200);
        let chip_rc = rect(COLOR_CHIP);
        render::round_fill(hdc, &chip_rc, 5, accent);

        for i in 0..SWATCHES {
            let r = swatch_rect(i);
            let c = swatch_color(i);
            let selected = st.color.is_some() && st.color == Some(c);
            if selected {
                let ring = rect((r.0 - 3, r.1 - 3, r.2 + 3, r.3 + 3));
                render::round_fill(hdc, &ring, 9, render::rgb(236, 236, 244));
            }
            render::round_fill(hdc, &rect(r), 7, c);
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
        alabel.top += 7;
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

        // Preview: both orientations, drawn with the real tab face.
        let box_rc = rect(PREVIEW_BOX);
        render::round_fill(hdc, &box_rc, 10, render::rgb(22, 22, 28));
        edge(hdc, &box_rc, render::rgb(48, 48, 58));
        label(hdc, "Preview", 284, 44, 400);

        let name = read_text(st.edit);
        preview(hdc, PREV_H, &name, accent, &st.style, false);
        preview(hdc, PREV_V, &name, accent, &st.style, true);

        // Tab shape.
        label(hdc, "Shape", 272, 202, 420);
        for (i, (name, shape)) in SHAPES.iter().enumerate() {
            chip(
                hdc,
                shape_rect(i),
                name,
                st.style.shape == *shape,
                st.hover == Hit::Shape(i),
            );
        }

        // Font family and size.
        label(hdc, "Font", 272, 254, 380);
        for (i, name) in FONTS.iter().enumerate() {
            chip(
                hdc,
                font_rect(i),
                name,
                st.style.font == *name,
                st.hover == Hit::Font(i),
            );
        }

        label(hdc, "Text size", 272, 338, 380);
        let mut sr = RECT {
            left: 390,
            top: 338,
            right: 498,
            bottom: 356,
        };
        let value = format!("{} px", st.style.size);
        let f = render::font(12, 600, "Segoe UI", 0);
        with_font(hdc, f, || {
            render::text_in(
                hdc,
                &value,
                &mut sr,
                render::rgb(200, 200, 214),
                flags() | windows::Win32::Graphics::Gdi::DT_RIGHT,
            );
        });
        slider(hdc, TRACK2, st.style.size, MIN_FONT, MAX_FONT, accent);

        label(hdc, "Weight", 272, 380, 380);
        chip(hdc, BOLD_BTN, "Bold", st.style.bold, st.hover == Hit::Bold);

        label(hdc, "Label position", 272, 430, 420);
        for (i, (name, align)) in ALIGNS.iter().enumerate() {
            chip(
                hdc,
                align_rect(i),
                name,
                st.style.align == *align,
                st.hover == Hit::Align(i),
            );
        }

        button(hdc, CANCEL, "Cancel", st.hover == Hit::Cancel, false);
        button(hdc, SAVE, "Save", st.hover == Hit::Save, true);

        // Back to a 1:1 mapping so the blit copies the bitmap pixel for pixel.
        let _ = SetMapMode(mem, MM_TEXT);
        let _ = SetWindowExtEx(mem, 1, 1, None);
        let _ = SetViewportExtEx(mem, 1, 1, None);
        let _ = BitBlt(dc, 0, 0, client.right, client.bottom, mem, 0, 0, SRCCOPY);
        SelectObject(mem, old_bmp);
        let _ = DeleteObject(HGDIOBJ(bmp.0));
        let _ = DeleteDC(mem);
        let _ = EndPaint(hwnd, &ps);
    }
}

/// Draw one preview tab, clipped to its chosen shape.
fn preview(
    hdc: HDC,
    r: (i32, i32, i32, i32),
    name: &str,
    accent: COLORREF,
    style: &TabStyle,
    vertical: bool,
) {
    let rc = rect(r);
    unsafe {
        let saved = SaveDC(hdc);
        let radius = style.radius(rc.right - rc.left, rc.bottom - rc.top, Scale::ONE);
        if radius > 0 {
            let _ = BeginPath(hdc);
            let _ = RoundRect(
                hdc,
                rc.left,
                rc.top,
                rc.right,
                rc.bottom,
                radius * 2,
                radius * 2,
            );
            let _ = EndPath(hdc);
            let _ = SelectClipPath(hdc, RGN_AND);
        }
        tab::paint_face(
            hdc,
            &rc,
            name,
            accent,
            style,
            vertical,
            false,
            false,
            Bar::Top,
            Scale::ONE,
        );
        let _ = RestoreDC(hdc, saved);
    }
}

/// Track, filled part, knob and value dot.
fn slider(hdc: HDC, track: (i32, i32, i32, i32), value: i32, min: i32, max: i32, accent: COLORREF) {
    let base = rect((track.0, track.1 - 2, track.2, track.3 + 2));
    render::round_fill(hdc, &base, 4, render::rgb(56, 56, 68));
    let kx = slider_x(track, value, min, max);
    let filled = rect((track.0, track.1 - 2, kx, track.3 + 2));
    if filled.right > filled.left {
        render::round_fill(hdc, &filled, 4, accent);
    }
    let knob = rect((kx - 7, track.1 - 9, kx + 7, track.3 + 9));
    render::round_fill(hdc, &knob, 7, render::rgb(236, 236, 244));
    let inner = rect((kx - 5, track.1 - 7, kx + 5, track.3 + 7));
    render::round_fill(hdc, &inner, 5, accent);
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

fn chip(hdc: HDC, r: (i32, i32, i32, i32), text: &str, selected: bool, hovered: bool) {
    let rc = rect(r);
    let (bg, fg) = if selected {
        (render::rgb(62, 58, 88), render::rgb(226, 220, 255))
    } else if hovered {
        (render::rgb(66, 66, 78), render::rgb(232, 232, 240))
    } else {
        (render::rgb(46, 46, 56), render::rgb(196, 196, 210))
    };
    render::round_fill(hdc, &rc, 7, bg);

    let mut t = rc;
    t.top += 6;
    let f = render::font(12, if selected { 600 } else { 400 }, "Segoe UI", 0);
    with_font(hdc, f, || {
        render::text_in(hdc, text, &mut t, fg, DT_CENTER | DT_SINGLELINE);
    });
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
