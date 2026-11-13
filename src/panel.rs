//! The desktop-attached panel.

use windows::core::w;
use windows::Win32::Foundation::{COLORREF, BOOL, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, ClientToScreen, CreateFontW, CreateRoundRectRgn, CreateSolidBrush, DeleteObject,
    DrawTextW, EndPaint, FillRect, HDC, HGDIOBJ, SelectObject, SetBkMode, SetTextColor, SetWindowRgn,
    CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DT_LEFT, DT_NOPREFIX, DT_TOP,
    DT_WORDBREAK, OUT_DEFAULT_PRECIS, PAINTSTRUCT, TRANSPARENT,
};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetClientRect, GetParent, IsWindowVisible,
    SetLayeredWindowAttributes, SetParent, SetWindowPos, ShowWindow, HMENU, HWND_TOP, LWA_ALPHA,
    MA_NOACTIVATE, SWP_NOACTIVATE, SW_HIDE, SW_SHOWNOACTIVATE, WM_ERASEBKGND, WM_MOUSEACTIVATE,
    WM_MOUSEMOVE, WM_PAINT, WM_TIMER, WS_CHILD, WS_CLIPSIBLINGS, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows::Win32::UI::WindowsAndMessaging::{GetWindowLongPtrW, SetWindowLongPtrW, GWL_STYLE};

use crate::{color, config, desktop};

pub fn hwnd() -> HWND {
    crate::panel_hwnd()
}

static GOT_MOUSE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn visible() -> bool {
    let h = hwnd();
    desktop::alive(h) && unsafe { IsWindowVisible(h).as_bool() }
}

/// Create the panel if it does not exist (or was destroyed by an explorer restart).
pub fn ensure() -> bool {
    let cur = hwnd();
    if desktop::alive(cur) {
        return true;
    }

    let host = desktop::find_host();
    let attached = desktop::alive(host.parent);

    // Create as a top-level popup and reparent afterwards. Creating a WS_CHILD
    // window directly with a parent owned by explorer.exe fails (and is not the
    // documented way to cross process boundaries).
    let ex = if attached {
        WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW
    } else {
        WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST
    };

    let h = unsafe {
        CreateWindowExW(
            ex,
            w!("FoldersSpikePanel"),
            w!("Folders"),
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
    };

    let h = match h {
        Ok(h) => h,
        Err(e) => {
            eprintln!("CreateWindowExW(panel) failed: {e:?}");
            return false;
        }
    };

    if attached {
        if let Err(e) = unsafe { SetParent(h, host.parent) } {
            eprintln!("SetParent(panel, desktop) failed: {e:?}");
        }
        // SetParent keeps the created style; a popup must become WS_CHILD to
        // behave (and be positioned) like a real child of the desktop.
        unsafe {
            let style = GetWindowLongPtrW(h, GWL_STYLE);
            let child = (WS_CHILD.0 | WS_CLIPSIBLINGS.0) as isize;
            let popup = WS_POPUP.0 as isize;
            SetWindowLongPtrW(h, GWL_STYLE, (style & !popup) | child);
        }
    }

    unsafe {
        let _ = SetLayeredWindowAttributes(h, COLORREF(0), 244, LWA_ALPHA);
    }

    crate::set_panel(h);
    place(h);

    let (pw, ph) = desktop::client_size(host.parent);
    let dpi = unsafe { GetDpiForWindow(h) };
    let text = format!(
        "attach   {}\nparent   {} ({}x{})\nedge     {}\nz-order  above SHELLDLL_DefView\ndpi      {}",
        host.source,
        desktop::class_of(host.parent),
        pw,
        ph,
        config::panel_dir(),
        dpi
    );
    if let Ok(mut info) = crate::INFO.lock() {
        *info = text;
    }

    println!("panel created  : {h:?} (attached={attached})");
    unsafe {
        let mut pr = RECT::default();
        let _ = windows::Win32::UI::WindowsAndMessaging::GetWindowRect(host.parent, &mut pr);
        let mut cp = POINT { x: 0, y: 0 };
        let _ = ClientToScreen(host.parent, &mut cp);
        println!("parent rect    : {pr:?}");
        println!("client origin  : {cp:?}");
        let mut own = RECT::default();
        let _ = windows::Win32::UI::WindowsAndMessaging::GetWindowRect(h, &mut own);
        println!("panel on screen: {own:?}");

        // z-order dump of the desktop's children, top first
        if std::env::var("FOLDERS_DEBUG").is_ok() {
            let mut child = windows::Win32::UI::WindowsAndMessaging::GetTopWindow(host.parent)
                .unwrap_or_default();
            let mut n = 0;
            while !child.is_invalid() && n < 8 {
                println!("  z[{n}] {:<22} {:?}", desktop::class_of(child), child);
                child = windows::Win32::UI::WindowsAndMessaging::GetWindow(
                    child,
                    windows::Win32::UI::WindowsAndMessaging::GW_HWNDNEXT,
                )
                .unwrap_or_default();
                n += 1;
            }
            desktop::dump_tree(host.progman, 0);
            desktop::dump_toplevel();
        }    }
    true
}

fn place(h: HWND) {
    let r = config::panel_rect();
    let w = r.right - r.left;
    let hh = r.bottom - r.top;

    let parent = unsafe { GetParent(h) }.unwrap_or_default();
    let (mut ox, mut oy) = (0, 0);
    if desktop::alive(parent) {
        let mut p = POINT::default();
        unsafe {
            let _ = ClientToScreen(parent, &mut p);
        }
        ox = p.x;
        oy = p.y;
    }

    unsafe {
        let _ = SetWindowPos(
            h,
            HWND_TOP,
            r.left - ox,
            r.top - oy,
            w,
            hh,
            SWP_NOACTIVATE,
        );
        let hrgn = CreateRoundRectRgn(0, 0, w + 1, hh + 1, 28, 28);
        let _ = SetWindowRgn(h, hrgn, BOOL(1));
    }
}

pub fn show() {
    if visible() {
        return;
    }
    if !ensure() {
        return;
    }
    let h = hwnd();
    place(h);
    unsafe {
        let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
    }
    println!("panel shown");
}

pub fn hide() {
    let h = hwnd();
    if desktop::alive(h) {
        unsafe {
            let _ = ShowWindow(h, SW_HIDE);
        }
        println!("panel hidden");
    }
}

pub fn toggle() {
    if visible() {
        hide();
    } else {
        show();
    }
}

pub unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            paint(hwnd);
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_MOUSEMOVE => {
            if !GOT_MOUSE.swap(true, std::sync::atomic::Ordering::Relaxed) {
                println!("panel received mouse input");
            }
            crate::kill_hide_timer();
            track_leave(hwnd);
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            crate::arm_hide_timer();
            LRESULT(0)
        }
        WM_TIMER if wp.0 == 2 => {
            crate::maybe_hide();
            LRESULT(0)
        }
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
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
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let hdc = BeginPaint(hwnd, &mut ps);
        let mut rc = RECT::default();
        let _ = GetClientRect(hwnd, &mut rc);

        let bg = CreateSolidBrush(color(26, 26, 29));
        FillRect(hdc, &rc, bg);
        let _ = DeleteObject(HGDIOBJ(bg.0));

        let mut accent = rc;
        accent.bottom = accent.top + 3;
        let ab = CreateSolidBrush(color(124, 108, 240));
        FillRect(hdc, &accent, ab);
        let _ = DeleteObject(HGDIOBJ(ab.0));

        let dpi = GetDpiForWindow(hwnd) as i32;
        let pad = 22 * dpi / 96;

        let mut r = RECT {
            left: rc.left + pad,
            top: rc.top + pad,
            right: rc.right - pad,
            bottom: rc.bottom - pad,
        };

        let title_font = CreateFontW(
            -(17 * dpi / 72),
            0,
            0,
            0,
            600,
            0,
            0,
            0,
            DEFAULT_CHARSET.0 as u32,
            OUT_DEFAULT_PRECIS.0 as u32,
            CLIP_DEFAULT_PRECIS.0 as u32,
            CLEARTYPE_QUALITY.0 as u32,
            0,
            w!("Segoe UI"),
        );

        let old = SelectObject(hdc, HGDIOBJ(title_font.0));
        SetBkMode(hdc, TRANSPARENT);
        SetTextColor(hdc, color(245, 245, 250));
        draw(hdc, "Desktop Groups", &mut r, 34 * dpi / 96);
        SelectObject(hdc, old);
        let _ = DeleteObject(HGDIOBJ(title_font.0));

        let sub_font = CreateFontW(
            -(10 * dpi / 72),
            0,
            0,
            0,
            400,
            0,
            0,
            0,
            DEFAULT_CHARSET.0 as u32,
            OUT_DEFAULT_PRECIS.0 as u32,
            CLIP_DEFAULT_PRECIS.0 as u32,
            CLEARTYPE_QUALITY.0 as u32,
            0,
            w!("Segoe UI"),
        );

        let old = SelectObject(hdc, HGDIOBJ(sub_font.0));
        SetTextColor(hdc, color(150, 150, 160));
        draw(hdc, "phase 0 - attach spike", &mut r, 22 * dpi / 96);
        SelectObject(hdc, old);
        let _ = DeleteObject(HGDIOBJ(sub_font.0));

        let mono_font = CreateFontW(
            -(9 * dpi / 72),
            0,
            0,
            0,
            400,
            0,
            0,
            0,
            DEFAULT_CHARSET.0 as u32,
            OUT_DEFAULT_PRECIS.0 as u32,
            CLIP_DEFAULT_PRECIS.0 as u32,
            CLEARTYPE_QUALITY.0 as u32,
            0,
            w!("Consolas"),
        );

        let old = SelectObject(hdc, HGDIOBJ(mono_font.0));
        SetTextColor(hdc, color(196, 200, 214));

        let info = crate::INFO.lock().map(|s| s.clone()).unwrap_or_default();
        let body = format!(
            "{info}\n\nhover the {} edge of the screen\n\nCtrl+Alt+Space   toggle\nCtrl+Alt+Q       quit",
            config::panel_dir()
        );
        draw(hdc, &body, &mut r, 6 * dpi / 96);

        SelectObject(hdc, old);
        let _ = DeleteObject(HGDIOBJ(mono_font.0));

        let _ = EndPaint(hwnd, &ps);
    }
}

fn draw(hdc: HDC, text: &str, rc: &mut RECT, gap: i32) {
    let mut buf: Vec<u16> = text.encode_utf16().collect();
    unsafe {
        DrawTextW(
            hdc,
            &mut buf[..],
            rc as *mut RECT,
            DT_LEFT | DT_TOP | DT_NOPREFIX | DT_WORDBREAK,
        );
    }
    rc.top += gap;
}
