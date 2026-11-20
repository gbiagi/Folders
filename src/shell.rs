//! Shell operations: launching an item, the verbs behind the icon menu, and
//! deleting a group's folder.

use std::path::{Path, PathBuf};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{ERROR_CANCELLED, HWND};
use windows::Win32::UI::Shell::{
    SHFileOperationW, SHOpenWithDialog, ShellExecuteExW, FOF_ALLOWUNDO, FOF_NOCONFIRMATION,
    FOF_NOERRORUI, FOF_SILENT, FOF_WANTNUKEWARNING, FO_DELETE, OAIF_ALLOW_REGISTRATION, OAIF_EXEC,
    OPENASINFO, SEE_MASK_FLAG_NO_UI, SEE_MASK_INVOKEIDLIST, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW,
    SHFILEOPSTRUCTW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

use crate::util;

pub fn launch(path: &Path) -> bool {
    open(path).is_ok()
}

/// Open with the shell's default verb: documents, folders, shortcuts.
pub fn open(path: &Path) -> Result<(), String> {
    execute(path, None, 0).map_err(|e| format!("Windows could not open {}. ({e})", path.display()))
}

/// Run through the shell's `runas` verb. Saying no to the UAC prompt is not an
/// error worth a dialog.
pub fn run_as_admin(path: &Path) -> Result<(), String> {
    match execute(path, Some("runas"), 0) {
        Ok(()) => Ok(()),
        Err(e) if e.code().0 as u32 & 0xFFFF == ERROR_CANCELLED.0 => Ok(()),
        Err(e) => Err(format!(
            "Windows could not start {} as administrator. ({e})",
            path.display()
        )),
    }
}

/// The classic "Open with" chooser.
pub fn open_with(path: &Path) -> Result<(), String> {
    let file = util::wide(path.as_os_str());
    let info = OPENASINFO {
        pcszFile: PCWSTR(file.as_ptr()),
        pcszClass: PCWSTR::null(),
        oaifInFlags: OAIF_ALLOW_REGISTRATION | OAIF_EXEC,
    };
    unsafe { SHOpenWithDialog(HWND::default(), &info) }
        .map_err(|e| format!("Windows could not show the Open with dialog. ({e})"))
}

pub fn properties(path: &Path) -> Result<(), String> {
    execute(path, Some("properties"), SEE_MASK_INVOKEIDLIST).map_err(|e| {
        format!(
            "Windows could not show the properties of {}. ({e})",
            path.display()
        )
    })
}

/// Show the item selected in its folder.
pub fn reveal(path: &Path) -> Result<(), String> {
    // `explorer.exe /select,"<path>"` rather than `std::process::Command`: a
    // spawned process would drag the whole of `std::process` into the exe.
    let file = util::wide_str("explorer.exe");
    let params = util::wide_str(&format!("/select,\"{}\"", path.display()));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(params.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe { ShellExecuteExW(&mut info) }.map_err(|e| format!("Could not open Explorer: {e}"))
}

/// `extra` adds mask bits, e.g. `SEE_MASK_INVOKEIDLIST` for `properties`.
fn execute(path: &Path, verb: Option<&str>, extra: u32) -> Result<(), windows::core::Error> {
    let file = util::wide(path.as_os_str());
    let verb_w = verb.map(util::wide_str);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: extra | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpVerb: match &verb_w {
            Some(v) => PCWSTR(v.as_ptr()),
            None => PCWSTR::null(),
        },
        lpFile: PCWSTR(file.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe { ShellExecuteExW(&mut info) }
}

/// Send a folder to the Recycle Bin. `Err` carries a sentence fit for the UI;
/// the caller keeps the group when the shell refuses.
pub fn recycle(path: &Path) -> Result<(), String> {
    // `SHFileOperationW` wants a full path, and the list is double-null
    // terminated because the same call can take several entries.
    let abs = absolute(path)?;
    let mut from = util::wide(abs.as_os_str());
    from.push(0);

    let flags =
        FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI | FOF_WANTNUKEWARNING;
    let mut op = SHFILEOPSTRUCTW {
        wFunc: FO_DELETE,
        pFrom: PCWSTR(from.as_ptr()),
        fFlags: flags.0 as u16,
        ..Default::default()
    };
    let code = unsafe { SHFileOperationW(&mut op) };
    if code != 0 {
        return Err(format!(
            "Windows could not move the folder to the Recycle Bin (error {code}). \
             Close anything that is using it and try again."
        ));
    }
    if op.fAnyOperationsAborted.as_bool() {
        return Err("The delete was cancelled.".to_string());
    }
    Ok(())
}

fn absolute(path: &Path) -> Result<PathBuf, String> {
    if path.is_absolute() {
        return Ok(path.to_path_buf());
    }
    std::env::current_dir()
        .map(|cwd| cwd.join(path))
        .map_err(|e| format!("Could not resolve the folder path: {e}"))
}
