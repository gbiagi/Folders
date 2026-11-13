//! Phase 0 spike: a panel that lives on the Windows desktop.
//!
//! Validates the only risky part of the whole project:
//!   * can we attach a window to the desktop tree?
//!   * is it above the wallpaper and the icons, below normal windows?
//!   * does it survive Win+D, DPI changes and an explorer.exe restart?
//!   * can an edge strip reveal it without polling or global hooks?
//!
//! Hotkeys: Ctrl+Alt+Space = toggle, Ctrl+Alt+Q = quit.

mod config;
mod desktop;
mod panel;
mod strip;

use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::Mutex;

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetCursorPos, GetMessageW, GetWindowRect, KillTimer, LoadCursorW, MSG,
    PostQuitMessage, RegisterClassW, SetTimer, ShowWindow, TranslateMessage, CS_HREDRAW, CS_VREDRAW,
    IDC_ARROW, SW_HIDE, WNDCLASSW,
};

pub static PANEL: AtomicIsize = AtomicIsize::new(0);
pub static STRIP: AtomicIsize = AtomicIsize::new(0);
pub static INFO: Mutex<String> = Mutex::new(String::new());

pub fn panel_hwnd() -> HWND {
    HWND(PANEL.load(Ordering::Relaxed) as *mut core::ffi::c_void)
}

pub fn strip_hwnd() -> HWND {
    HWND(STRIP.load(Ordering::Relaxed) as *mut core::ffi::c_void)
}

pub fn set_panel(h: HWND) {
    PANEL.store(h.0 as isize, Ordering::Relaxed);
}

pub fn set_strip(h: HWND) {
    STRIP.store(h.0 as isize, Ordering::Relaxed);
}

pub fn instance() -> HINSTANCE {
    unsafe { HINSTANCE(GetModuleHandleW(None).expect("GetModuleHandleW").0) }
}

/// Arm a one-shot hide check. Called on mouse-leave from either window.
pub fn arm_hide_timer() {
    let p = panel_hwnd();
    if desktop::alive(p) {
        unsafe {
            SetTimer(p, 2, 260, None);
        }
    }
}

pub fn kill_hide_timer() {
    let p = panel_hwnd();
    if desktop::alive(p) {
        unsafe {
            let _ = KillTimer(p, 2);
        }
    }
}

/// Timer fires 260ms after the cursor left a window: hide only if it is not
/// over the panel or the strip (moving strip -> panel must not flicker).
pub fn maybe_hide() {
    let p = panel_hwnd();
    if !desktop::alive(p) {
        return;
    }
    unsafe {
        let _ = KillTimer(p, 2);
    }

    let mut pt = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut pt);
    }

    let over_panel = point_in_window(p, pt);
    let over_strip = point_in_window(strip_hwnd(), pt);

    if !over_panel && !over_strip {
        unsafe {
            let _ = ShowWindow(p, SW_HIDE);
        }
        println!("panel hidden");
    }
}

fn point_in_window(h: HWND, pt: POINT) -> bool {
    if !desktop::alive(h) {
        return false;
    }
    let mut r = windows::Win32::Foundation::RECT::default();
    if unsafe { GetWindowRect(h, &mut r) }.is_err() {
        return false;
    }
    pt.x >= r.left && pt.x < r.right && pt.y >= r.top && pt.y < r.bottom
}

fn register_class(
    name: PCWSTR,
    proc_: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT,
) -> bool {
    let wc = WNDCLASSW {
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(proc_),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: instance(),
        hIcon: Default::default(),
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default(),
        hbrBackground: Default::default(),
        lpszMenuName: PCWSTR::null(),
        lpszClassName: name,
    };
    unsafe { RegisterClassW(&wc) != 0 }
}

fn main() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);

        if !register_class(w!("FoldersSpikePanel"), panel::wndproc) {
            eprintln!("RegisterClassW(panel) failed");
        }
        if !register_class(w!("FoldersSpikeStrip"), strip::wndproc) {
            eprintln!("RegisterClassW(strip) failed");
        }

        let host = desktop::find_host();
        println!("desktop host   : {}", host.source);
        println!("parent class   : {}", desktop::class_of(host.parent));
        println!("parent client  : {:?}", desktop::client_size(host.parent));
        println!("panel rect     : {:?}", config::panel_rect());
        println!("strip rect     : {:?}", config::strip_rect());

        if strip::create().is_none() {
            eprintln!("could not create the edge strip");
            PostQuitMessage(1);
        }
        if !panel::ensure() {
            eprintln!("could not create the panel");
        }
        if std::env::var("FOLDERS_SHOW").is_ok() {
            panel::show();
        }

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

/// Log a line to the console and remember a note for the panel face.
pub fn note(line: impl AsRef<str>) {
    println!("{}", line.as_ref());
}

pub fn color(r: u8, g: u8, b: u8) -> COLORREF {
    COLORREF((r as u32) | ((g as u32) << 8) | ((b as u32) << 16))
}
