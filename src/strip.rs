//! Invisible screen-edge strip that reveals the panel.
//!
//! 2px wide, topmost, alpha 1/255 so it is invisible but still hit-testable.
//! No polling, no global mouse hook: hover arrives as a normal WM_MOUSEMOVE.

use windows::core::w;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateSolidBrush, DeleteObject, EndPaint, FillRect, HGDIOBJ, PAINTSTRUCT,
};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, TrackMouseEvent, MOD_ALT, MOD_CONTROL, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetClientRect, HMENU, HWND_TOPMOST, LWA_ALPHA, PostQuitMessage,
    SetLayeredWindowAttributes, SetWindowPos, ShowWindow, SWP_NOACTIVATE, SW_SHOWNOACTIVATE,
    WM_DISPLAYCHANGE, WM_HOTKEY, WM_MOUSEMOVE, WM_PAINT, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

use crate::{color, config, panel};

pub fn create() -> Option<HWND> {
    let r = config::strip_rect();
    let h = unsafe {
        CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST,
            w!("FoldersSpikeStrip"),
            w!("Folders strip"),
            WS_POPUP,
            r.left,
            r.top,
            r.right - r.left,
            r.bottom - r.top,
            HWND::default(),
            HMENU::default(),
            crate::instance(),
            None,
        )
    };

    let h = match h {
        Ok(h) => h,
        Err(e) => {
            eprintln!("CreateWindowExW(strip) failed: {e:?}");
            return None;
        }
    };

    unsafe {
        // 1/255 alpha: invisible to the eye, still receives the mouse.
        let _ = SetLayeredWindowAttributes(h, COLORREF(0), 1, LWA_ALPHA);
        let _ = SetWindowPos(
            h,
            HWND_TOPMOST,
            r.left,
            r.top,
            r.right - r.left,
            r.bottom - r.top,
            SWP_NOACTIVATE,
        );
        let _ = ShowWindow(h, SW_SHOWNOACTIVATE);

        // Ctrl+Alt+Space toggles, Ctrl+Alt+Q quits (no tray icon yet).
        let _ = RegisterHotKey(h, 1, MOD_CONTROL | MOD_ALT, b' ' as u32);
        let _ = RegisterHotKey(h, 2, MOD_CONTROL | MOD_ALT, b'Q' as u32);
    }

    crate::set_strip(h);
    Some(h)
}

fn reposition(h: HWND) {
    let r = config::strip_rect();
    unsafe {
        let _ = SetWindowPos(
            h,
            HWND_TOPMOST,
            r.left,
            r.top,
            r.right - r.left,
            r.bottom - r.top,
            SWP_NOACTIVATE,
        );
    }
}

pub unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEMOVE => {
            panel::show();
            let mut t = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            let _ = TrackMouseEvent(&mut t);
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            crate::arm_hide_timer();
            LRESULT(0)
        }
        WM_HOTKEY => {
            match wp.0 as i32 {
                1 => panel::toggle(),
                2 => PostQuitMessage(0),
                _ => {}
            }
            LRESULT(0)
        }
        WM_DISPLAYCHANGE => {
            reposition(hwnd);
            LRESULT(0)
        }
        WM_PAINT => {
            // Must paint something so the layered surface is well defined.
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(hwnd, &mut ps);
            let mut rc = RECT::default();
            let _ = GetClientRect(hwnd, &mut rc);
            let b = CreateSolidBrush(color(0, 0, 0));
            FillRect(hdc, &rc, b);
            let _ = DeleteObject(HGDIOBJ(b.0));
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}
