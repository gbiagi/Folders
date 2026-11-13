//! Locating and attaching to the desktop window tree.
//!
//! Explorer's desktop is `Progman -> SHELLDLL_DefView -> SysListView32`.
//! When wallpaper slideshows / third-party wallpapers are active, `DefView`
//! can live under a top-level `WorkerW` instead, so both are handled.
//!
//! Our panel is created as a child of `DefView`'s parent and placed at the top
//! of that parent's z-order. Result: above the wallpaper, above the desktop
//! icons, below every normal application window, and it disappears together
//! with the desktop (Win+D, Show desktop).

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, FindWindowW, GetClassNameW, GetClientRect, GetParent, IsWindow,
};

#[allow(dead_code)] // handles are kept for the next phases (icon layout, hiding)
pub struct DesktopHost {
    pub progman: HWND,
    pub defview: Option<HWND>,
    pub parent: HWND,
    pub source: String,
}

pub fn find_host() -> DesktopHost {
    let progman = unsafe { FindWindowW(w!("Progman"), PCWSTR::null()) }.unwrap_or_default();

    // Common case (Win10 22H2): DefView is a direct child of Progman.
    if let Ok(dv) = unsafe { FindWindowExW(progman, HWND::default(), w!("SHELLDLL_DefView"), PCWSTR::null()) } {
        let parent = unsafe { GetParent(dv) }.unwrap_or(progman);
        return DesktopHost {
            progman,
            defview: Some(dv),
            parent,
            source: format!("Progman -> SHELLDLL_DefView (parent: {})", class_of(parent)),
        };
    }

    // Wallpaper slideshow / animated wallpaper: DefView under a top-level WorkerW.
    let mut sibling = HWND::default();
    loop {
        let next = unsafe { FindWindowExW(HWND::default(), sibling, w!("WorkerW"), PCWSTR::null()) };
        match next {
            Ok(h) if !h.is_invalid() => {
                sibling = h;
                if let Ok(dv) =
                    unsafe { FindWindowExW(h, HWND::default(), w!("SHELLDLL_DefView"), PCWSTR::null()) }
                {
                    return DesktopHost {
                        progman,
                        defview: Some(dv),
                        parent: h,
                        source: "WorkerW -> SHELLDLL_DefView".to_string(),
                    };
                }
            }
            _ => break,
        }
    }

    DesktopHost {
        progman,
        defview: None,
        parent: progman,
        source: "fallback: Progman (DefView not found)".to_string(),
    }
}

pub fn class_of(h: HWND) -> String {
    let mut buf = [0u16; 256];
    let n = unsafe { GetClassNameW(h, &mut buf) };
    if n <= 0 {
        return "<none>".to_string();
    }
    String::from_utf16_lossy(&buf[..n as usize])
}

pub fn client_size(h: HWND) -> (i32, i32) {
    let mut r = windows::Win32::Foundation::RECT::default();
    if unsafe { GetClientRect(h, &mut r) }.is_err() {
        return (0, 0);
    }
    (r.right - r.left, r.bottom - r.top)
}

pub fn alive(h: HWND) -> bool {
    !h.is_invalid() && unsafe { IsWindow(h).as_bool() }
}

/// Debug helper: print a window and its children up to `depth`.
pub fn dump_tree(h: HWND, depth: usize) {
    if !alive(h) || depth > 2 {
        return;
    }
    let pad = "  ".repeat(depth + 1);
    println!("{pad}{:<24} {:?}", class_of(h), h);
    let mut child = unsafe { windows::Win32::UI::WindowsAndMessaging::GetTopWindow(h) }
        .unwrap_or_default();
    let mut n = 0;
    while alive(child) && n < 6 {
        dump_tree(child, depth + 1);
        child = unsafe {
            windows::Win32::UI::WindowsAndMessaging::GetWindow(
                child,
                windows::Win32::UI::WindowsAndMessaging::GW_HWNDNEXT,
            )
        }
        .unwrap_or_default();
        n += 1;
    }
}

/// Debug helper: print the first few top level windows in z-order.
pub fn dump_toplevel() {
    let mut h = unsafe { windows::Win32::UI::WindowsAndMessaging::GetTopWindow(HWND::default()) }
        .unwrap_or_default();
    let mut n = 0;
    while alive(h) && n < 12 {
        println!("top[{n}] {:<24} {:?}", class_of(h), h);
        h = unsafe {
            windows::Win32::UI::WindowsAndMessaging::GetWindow(
                h,
                windows::Win32::UI::WindowsAndMessaging::GW_HWNDNEXT,
            )
        }
        .unwrap_or_default();
        n += 1;
    }
}
