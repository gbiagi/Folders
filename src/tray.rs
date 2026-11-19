//! Notification-area icon: a way to see that Folders is running and reach the
//! few global actions (new group, show groups, hide all, autostart, exit).
//!
//! The icon is owned by a hidden window of class `FoldersTray`; the tray menu
//! runs a nested message loop, so the `App` borrow is taken only before and
//! after it, never across it.

use std::cell::Cell;
use std::sync::atomic::{AtomicU32, Ordering};

use windows::core::{w, GUID, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconGetRect, Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD,
    NIM_DELETE, NOTIFYICONDATAW, NOTIFYICONIDENTIFIER,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DefWindowProcW, DestroyIcon, DestroyMenu, GetCursorPos,
    GetForegroundWindow, PostMessageW, PostQuitMessage, RegisterWindowMessageW,
    SetForegroundWindow, TrackPopupMenu, HMENU, MENU_ITEM_FLAGS, MF_CHECKED, MF_SEPARATOR,
    MF_STRING, TPM_LEFTALIGN, TPM_NONOTIFY, TPM_RETURNCMD, TPM_TOPALIGN, WM_APP, WM_LBUTTONUP,
    WM_RBUTTONUP,
};

use crate::app;
use crate::icon;

const WM_TRAY: u32 = WM_APP + 1;
const WM_TRAY_MENU: u32 = WM_APP + 2;
const MENU_NEW: usize = 1;
const MENU_SHOW: usize = 2;
const MENU_HIDE: usize = 3;
const MENU_AUTOSTART: usize = 4;
const MENU_EXIT: usize = 5;

static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);

thread_local! {
    /// `(window, icon)`, both as raw handles; 0 = none.
    static STATE: Cell<(isize, isize)> = const { Cell::new((0, 0)) };
}

pub fn init(owner: HWND) {
    TASKBAR_CREATED.store(
        unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) },
        Ordering::Relaxed,
    );
    let hicon = icon::app_icon().map(|h| h.0 as isize).unwrap_or(0);
    STATE.set((owner.0 as isize, hicon));
    if hicon == 0 {
        crate::log!("tray: could not create the icon");
    }
    add();
}

fn nid(owner: HWND, hicon: isize) -> NOTIFYICONDATAW {
    let mut nid = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: owner,
        uID: 1,
        uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
        uCallbackMessage: WM_TRAY,
        hIcon: windows::Win32::UI::WindowsAndMessaging::HICON(hicon as *mut std::ffi::c_void),
        ..Default::default()
    };
    let tip: Vec<u16> = "Folders — right-click for options"
        .encode_utf16()
        .take(nid.szTip.len() - 1)
        .collect();
    nid.szTip[..tip.len()].copy_from_slice(&tip);
    nid
}

fn add() {
    let (hwnd, hicon) = STATE.get();
    if hwnd == 0 || hicon == 0 {
        return;
    }
    let owner = HWND(hwnd as *mut std::ffi::c_void);
    let data = nid(owner, hicon);
    let ok = unsafe { Shell_NotifyIconW(NIM_ADD, &data) };
    let location = unsafe {
        let id = NOTIFYICONIDENTIFIER {
            cbSize: std::mem::size_of::<NOTIFYICONIDENTIFIER>() as u32,
            hWnd: owner,
            uID: 1,
            guidItem: GUID::zeroed(),
        };
        Shell_NotifyIconGetRect(&id).ok()
    };
    crate::log!(
        "tray: icon added (hwnd {hwnd}, ok={}, rect={:?})",
        ok.as_bool(),
        location
    );
}

/// Remove the icon and free the HICON. Safe to call more than once.
pub fn remove() {
    let (hwnd, hicon) = STATE.get();
    if hwnd == 0 {
        return;
    }
    let owner = HWND(hwnd as *mut std::ffi::c_void);
    let data = nid(owner, hicon);
    unsafe {
        let _ = Shell_NotifyIconW(NIM_DELETE, &data);
        if hicon != 0 {
            let _ = DestroyIcon(windows::Win32::UI::WindowsAndMessaging::HICON(
                hicon as *mut std::ffi::c_void,
            ));
        }
    }
    STATE.set((0, 0));
    crate::log!("tray: icon removed");
}

pub unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_TRAY_MENU {
        menu(hwnd);
        return LRESULT(0);
    }
    if msg == WM_TRAY {
        match (lp.0 as u32) & 0xFFFF {
            WM_LBUTTONUP => {
                let _ = app::try_with(|a| a.toggle(0));
            }
            // Open the menu on the next message: if it opened inside this
            // button-up the same click could be read as a menu selection, and
            // near the taskbar the item under the pointer is the last one.
            WM_RBUTTONUP | 0x007B => {
                let _ = PostMessageW(hwnd, WM_TRAY_MENU, WPARAM(0), LPARAM(0));
            }
            _ => {}
        }
        return LRESULT(0);
    }
    if msg != 0 && msg == TASKBAR_CREATED.load(Ordering::Relaxed) {
        // Explorer restarted: the icon went with it.
        add();
        return LRESULT(0);
    }
    DefWindowProcW(hwnd, msg, wp, lp)
}

fn menu(owner: HWND) {
    let autostart = app::try_with(|a| a.autostart()).unwrap_or(false);

    unsafe {
        let menu = match CreatePopupMenu() {
            Ok(m) => m,
            Err(_) => return,
        };
        add_item(menu, MENU_NEW, "New group...", MENU_ITEM_FLAGS(0));
        add_item(menu, MENU_SHOW, "Show groups", MENU_ITEM_FLAGS(0));
        add_item(menu, MENU_HIDE, "Hide all panels", MENU_ITEM_FLAGS(0));
        append(menu, MF_SEPARATOR, 0, "");
        add_item(
            menu,
            MENU_AUTOSTART,
            "Start with Windows",
            if autostart {
                MF_CHECKED
            } else {
                MENU_ITEM_FLAGS(0)
            },
        );
        append(menu, MF_SEPARATOR, 0, "");
        add_item(menu, MENU_EXIT, "Exit", MENU_ITEM_FLAGS(0));

        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let prev = GetForegroundWindow();
        let _ = SetForegroundWindow(owner);
        let cmd = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_NONOTIFY | TPM_LEFTALIGN | TPM_TOPALIGN,
            pt.x,
            pt.y,
            0,
            owner,
            None,
        )
        .0;
        crate::log!("tray: menu cmd {cmd} at ({}, {})", pt.x, pt.y);
        // The classic popup-menu dance, otherwise the menu can stick around.
        let _ = PostMessageW(owner, 0, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
        if !prev.is_invalid() && prev != owner {
            let _ = SetForegroundWindow(prev);
        }

        match cmd as usize {
            MENU_NEW => crate::tab::new_group(),
            MENU_SHOW => {
                let _ = app::try_with(|a| a.show(0));
            }
            MENU_HIDE => {
                let _ = app::try_with(|a| a.hide_all());
            }
            MENU_AUTOSTART => {
                let on = app::try_with(|a| {
                    let on = !a.autostart();
                    a.set_autostart(on);
                    on
                })
                .unwrap_or(false);
                crate::log!("tray: autostart -> {on}");
            }
            MENU_EXIT => {
                remove();
                PostQuitMessage(0);
            }
            _ => {}
        }
    }
}

fn append(menu: HMENU, flags: MENU_ITEM_FLAGS, id: usize, text: &str) {
    let wide = crate::util::wide_str(text);
    unsafe {
        let _ = AppendMenuW(menu, flags, id, PCWSTR(wide.as_ptr()));
    }
}

fn add_item(menu: HMENU, id: usize, text: &str, flags: MENU_ITEM_FLAGS) {
    append(menu, MF_STRING | flags, id, text);
}
