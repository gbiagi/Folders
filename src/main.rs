#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! Folders: desktop groups for Windows.
//!
//! Every subfolder of the configured root becomes a group. Each group gets a
//! tab handle anchored to a screen edge and its own panel window. Both live in
//! the desktop window tree (`Progman`), so they only show up when the desktop
//! does and never float above games or fullscreen video.
//!
//! Hotkeys: Ctrl+Alt+Space = first group, Ctrl+Alt+H = hide all, Ctrl+Alt+Q = quit.
//! The tray icon mirrors those actions and toggles autostart.

/// Log one line when `FOLDERS_LOG` is set (release builds have no console).
#[macro_export]
macro_rules! log {
    ($($arg:tt)*) => {
        $crate::logging::line(format_args!($($arg)*))
    };
}

mod app;
mod config;
mod desktop;
mod drop;
mod edit;
mod groups;
mod icon;
mod icons;
mod logging;
mod panel;
mod prompt;
mod render;
mod shell;
mod startup;
mod tab;
mod tray;
mod util;

use std::sync::atomic::{AtomicU32, Ordering};

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{
    GetLastError, ERROR_ALREADY_EXISTS, HINSTANCE, HWND, LPARAM, LRESULT, WPARAM,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Ole::{OleInitialize, OleUninitialize};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, MOD_ALT, MOD_CONTROL};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, LoadCursorW, PostQuitMessage,
    RegisterClassW, RegisterWindowMessageW, TranslateMessage, CS_HREDRAW, CS_VREDRAW, HMENU,
    IDC_ARROW, MSG, SPI_SETWORKAREA, SW_HIDE, WM_DISPLAYCHANGE, WM_DPICHANGED, WM_HOTKEY,
    WM_SETTINGCHANGE, WM_TIMER, WNDCLASSW, WS_EX_TOOLWINDOW, WS_POPUP,
};

use crate::app::App;

/// Broadcast by explorer.exe when it (re)starts: our windows die with it.
static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);

pub fn instance() -> HINSTANCE {
    unsafe { HINSTANCE(GetModuleHandleW(None).expect("GetModuleHandleW").0) }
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

/// Hidden window that owns the global hotkeys.
unsafe extern "system" fn hotkey_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_HOTKEY => {
            match wp.0 as i32 {
                1 => {
                    let _ = app::try_with(|a| a.toggle(0));
                }
                3 => {
                    let _ = app::try_with(|a| a.hide_all());
                }
                2 => PostQuitMessage(0),
                _ => {}
            }
            LRESULT(0)
        }
        WM_TIMER if wp.0 == 1 => {
            // Cheap desktop-integrity watchdog (every 2 s, a few API calls).
            app::check_host();
            LRESULT(0)
        }
        WM_DISPLAYCHANGE => {
            // Monitors changed: re-read their work areas and re-place everything.
            let _ = app::try_with(|a| a.reflow());
            LRESULT(0)
        }
        WM_DPICHANGED => {
            // Settings > Scale changed the density of a display: the cached
            // work areas are fine, but every metric grows or shrinks.
            let _ = app::try_with(|a| a.reflow());
            LRESULT(0)
        }
        WM_SETTINGCHANGE if wp.0 as u32 == SPI_SETWORKAREA.0 => {
            // The taskbar moved or changed size: the usable areas changed too.
            let _ = app::try_with(|a| a.reflow());
            LRESULT(0)
        }
        m if m == TASKBAR_CREATED.load(Ordering::Relaxed) => {
            app::respawn();
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

fn main() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        // OLE (not just COM): RegisterDragDrop and the shell's drag source both
        // need the apartment and the OLE drag-drop machinery.
        let _ = OleInitialize(None);

        // Single instance: a second copy would duplicate every tab.
        let mutex = CreateMutexW(None, false, w!("Local\\FoldersApp"));
        match mutex {
            Ok(m) => {
                if GetLastError() == ERROR_ALREADY_EXISTS {
                    crate::log!("Folders is already running");
                    return;
                }
                Box::leak(Box::new(m)); // hold it for the process lifetime
            }
            Err(e) => crate::log!("CreateMutexW failed: {e:?}"),
        }

        if !register_class(w!("FoldersTab"), tab::wndproc) {
            crate::log!("RegisterClassW(FoldersTab) failed");
        }
        if !register_class(w!("FoldersPanel"), panel::wndproc) {
            crate::log!("RegisterClassW(FoldersPanel) failed");
        }
        if !register_class(w!("FoldersHotkey"), hotkey_proc) {
            crate::log!("RegisterClassW(FoldersHotkey) failed");
        }
        if !register_class(w!("FoldersPrompt"), prompt::wndproc) {
            crate::log!("RegisterClassW(FoldersPrompt) failed");
        }
        if !register_class(w!("FoldersEdit"), edit::wndproc) {
            crate::log!("RegisterClassW(FoldersEdit) failed");
        }
        if !register_class(w!("FoldersTray"), tray::wndproc) {
            crate::log!("RegisterClassW(FoldersTray) failed");
        }

        let cfg = config::Config::load();
        crate::log!("root           : {}", cfg.root);
        crate::log!("groups         : {}", cfg.groups.len());
        for m in config::monitors() {
            crate::log!(
                "display        : {} {:?} @ {} dpi{}",
                m.device,
                m.work,
                m.dpi,
                if m.primary { " (primary)" } else { "" }
            );
        }

        startup::apply(cfg.autostart);

        let host = desktop::find_host();
        crate::log!("desktop host   : {}", host.source);

        let mut app = App::new(cfg);
        app.host = host.parent;
        app::init(app);
        app::create_tabs();

        if std::env::var("FOLDERS_DEBUG").is_ok() {
            // Concrete rects make a "my tab is on the wrong screen" report easy
            // to check, and confirm the DPI scale each window was laid out with.
            let _ = app::try_with(|a| {
                for (i, g) in a.groups.iter().enumerate() {
                    let d = g.display();
                    crate::log!(
                        "group {i:<2} {:<16} {:?} on {} @ {} dpi",
                        g.name,
                        g.tab_rect(),
                        if d.primary {
                            "primary"
                        } else {
                            d.device.as_str()
                        },
                        d.dpi
                    );
                }
            });
        }

        TASKBAR_CREATED.store(
            RegisterWindowMessageW(w!("TaskbarCreated")),
            Ordering::Relaxed,
        );

        // Hotkeys need a window to receive WM_HOTKEY; it stays hidden.
        let hk = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            w!("FoldersHotkey"),
            w!("Folders"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            HWND::default(),
            HMENU::default(),
            instance(),
            None,
        );
        match hk {
            Ok(h) => {
                let _ = RegisterHotKey(h, 1, MOD_CONTROL | MOD_ALT, b' ' as u32);
                let _ = RegisterHotKey(h, 2, MOD_CONTROL | MOD_ALT, b'Q' as u32);
                let _ = RegisterHotKey(h, 3, MOD_CONTROL | MOD_ALT, b'H' as u32);
                let _ = windows::Win32::UI::WindowsAndMessaging::SetTimer(h, 1, 2000, None);
                let _ = windows::Win32::UI::WindowsAndMessaging::ShowWindow(h, SW_HIDE);
                let _ = app::try_with(|a| a.main = h);
            }
            Err(e) => crate::log!("hotkey window failed: {e:?}"),
        }

        if let Ok(show) = std::env::var("FOLDERS_SHOW") {
            // Debug knob: the group to open at startup (`1`, `2`... default 0).
            let idx = show.parse().unwrap_or(0);
            let _ = app::try_with(|a| a.show(idx));
        }

        // Hidden window that owns the notification-area icon.
        match CreateWindowExW(
            WS_EX_TOOLWINDOW,
            w!("FoldersTray"),
            w!("Folders"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            HWND::default(),
            HMENU::default(),
            instance(),
            None,
        ) {
            Ok(h) => tray::init(h),
            Err(e) => crate::log!("tray window failed: {e:?}"),
        }

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        tray::remove();
        OleUninitialize();
    }
}
