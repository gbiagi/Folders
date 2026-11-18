//! Dropping desktop icons on a tab: the files move into that group's folder.
//!
//! Explorer starts an OLE drag for desktop items, so every tab registers an
//! `IDropTarget` while it exists. That gives the drag cursor (`Move`, or "no
//! entry" for items without a file) for free, and it means the desktop never
//! sees the drop: the tab window sits above it and is the hit-test result.
//!
//! Only `CF_HDROP` is accepted. Virtual shell items (Recycle Bin, This PC)
//! carry no file path and are refused with `DROPEFFECT_NONE`.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use windows::core::implement;
use windows::Win32::Foundation::{HWND, POINTL};
use windows::Win32::System::Com::{IDataObject, DVASPECT_CONTENT, FORMATETC, TYMED_HGLOBAL};
use windows::Win32::System::Ole::{
    IDropTarget, IDropTarget_Impl, RegisterDragDrop, ReleaseStgMedium, RevokeDragDrop, CF_HDROP,
    DROPEFFECT, DROPEFFECT_MOVE, DROPEFFECT_NONE,
};
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};

use crate::app;

/// `MoveFileEx` reports a cross-volume rename with this error; the move then
/// has to fall back to copy + delete.
const ERROR_NOT_SAME_DEVICE: i32 = 17;

thread_local! {
    /// One reference per live tab. `RegisterDragDrop` takes its own, but holding
    /// ours makes the lifetime explicit and keeps the object alive even if OLE
    /// declines to.
    static TARGETS: RefCell<HashMap<isize, IDropTarget>> = RefCell::new(HashMap::new());
}

/// Register `hwnd` as a drop target for the group at `idx`.
pub fn install(hwnd: HWND, idx: usize) {
    let target: IDropTarget = Target {
        idx,
        files: Cell::new(false),
    }
    .into();
    match unsafe { RegisterDragDrop(hwnd, &target) } {
        Ok(()) => {
            TARGETS.with(|m| m.borrow_mut().insert(hwnd.0 as isize, target));
            crate::log!("tab {idx}: drop target ready");
        }
        Err(e) => crate::log!("tab {idx}: RegisterDragDrop failed: {e:?}"),
    }
}

/// Called from `WM_DESTROY`: OLE keeps the target alive until this runs.
pub fn remove(hwnd: HWND) {
    unsafe {
        let _ = RevokeDragDrop(hwnd);
    }
    TARGETS.with(|m| m.borrow_mut().remove(&(hwnd.0 as isize)));
}

#[implement(IDropTarget)]
struct Target {
    idx: usize,
    /// Whether the drag in progress carries file paths. Recomputed on every
    /// `DragEnter` so `DragOver` stays a couple of instructions.
    files: Cell<bool>,
}

impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(
        &self,
        pdataobj: Option<&IDataObject>,
        _keys: MODIFIERKEYS_FLAGS,
        _pt: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> windows::core::Result<()> {
        let files = pdataobj
            .and_then(|o| unsafe { paths_of(o) })
            .is_some_and(|p| !p.is_empty());
        self.files.set(files);
        crate::log!("drop: enter tab {} files={files}", self.idx);
        set_effect(
            effect,
            if files {
                DROPEFFECT_MOVE
            } else {
                DROPEFFECT_NONE
            },
        );
        if files {
            let idx = self.idx;
            let _ = app::try_with(|a| a.set_drop_hot(Some(idx)));
        }
        Ok(())
    }

    fn DragOver(
        &self,
        _keys: MODIFIERKEYS_FLAGS,
        _pt: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> windows::core::Result<()> {
        set_effect(
            effect,
            if self.files.get() {
                DROPEFFECT_MOVE
            } else {
                DROPEFFECT_NONE
            },
        );
        Ok(())
    }

    fn DragLeave(&self) -> windows::core::Result<()> {
        // OLE reports `DragLeave` on the old target around `DragEnter` on the
        // new one; clearing unconditionally would drop the new tab's frame.
        self.files.set(false);
        let idx = self.idx;
        let _ = app::try_with(|a| a.clear_drop_hot(idx));
        Ok(())
    }

    fn Drop(
        &self,
        pdataobj: Option<&IDataObject>,
        _keys: MODIFIERKEYS_FLAGS,
        _pt: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> windows::core::Result<()> {
        self.files.set(false);
        let paths = pdataobj
            .and_then(|o| unsafe { paths_of(o) })
            .unwrap_or_default();
        crate::log!("drop: drop tab {} paths={}", self.idx, paths.len());
        let moved = if paths.is_empty() {
            0
        } else {
            let idx = self.idx;
            app::try_with(|a| a.accept_drop(idx, paths)).unwrap_or(0)
        };
        set_effect(
            effect,
            if moved > 0 {
                DROPEFFECT_MOVE
            } else {
                DROPEFFECT_NONE
            },
        );
        let idx = self.idx;
        let _ = app::try_with(|a| a.clear_drop_hot(idx));
        Ok(())
    }
}

fn set_effect(effect: *mut DROPEFFECT, value: DROPEFFECT) {
    if !effect.is_null() {
        unsafe {
            *effect = value;
        }
    }
}

/// The paths in a `CF_HDROP` payload, or `None` when the data object has no
/// file list (a virtual item, or a source that only offers other formats).
unsafe fn paths_of(obj: &IDataObject) -> Option<Vec<PathBuf>> {
    let fmt = FORMATETC {
        cfFormat: CF_HDROP.0,
        ptd: std::ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
    };
    // `GetData` hands us a medium that must be released exactly once, whatever
    // happens next.
    let mut medium = obj.GetData(&fmt).ok()?;
    let mut paths = Vec::new();
    if medium.tymed == TYMED_HGLOBAL.0 as u32 {
        let drop = HDROP(medium.u.hGlobal.0);
        let count = DragQueryFileW(drop, u32::MAX, None);
        for i in 0..count {
            let len = DragQueryFileW(drop, i, None) as usize;
            if len == 0 {
                continue;
            }
            let mut buf = vec![0u16; len + 1];
            let n = DragQueryFileW(drop, i, Some(&mut buf)) as usize;
            if n > 0 {
                paths.push(PathBuf::from(String::from_utf16_lossy(&buf[..n])));
            }
        }
    }
    ReleaseStgMedium(&mut medium);
    Some(paths)
}

/// Move every dropped path into `dir`; returns how many landed.
pub fn move_paths(dir: &Path, paths: &[PathBuf]) -> usize {
    let mut moved = 0;
    for src in paths {
        // Dropping the group's own folder (or a parent of it) onto the tab
        // would try to put a folder inside itself.
        if dir.starts_with(src) {
            crate::log!("drop: skipped {} (contains the group)", src.display());
            continue;
        }
        // Already where it would land: leave it alone instead of making a
        // duplicate-looking "name (2)".
        if src.parent() == Some(dir) {
            crate::log!("drop: {} is already in the group", src.display());
            continue;
        }
        match move_one(dir, src) {
            Ok(dst) => {
                moved += 1;
                crate::log!("drop: {} -> {}", src.display(), dst.display());
            }
            Err(e) => crate::log!("drop: {}: {e}", src.display()),
        }
    }
    moved
}

fn move_one(dir: &Path, src: &Path) -> std::io::Result<PathBuf> {
    let name = src
        .file_name()
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "no file name"))?;
    let dst = unique(dir, name, src.is_dir());
    match std::fs::rename(src, &dst) {
        Ok(()) => Ok(dst),
        // Different volume (or the desktop is redirected to another drive):
        // copy the tree over, then drop the original.
        Err(e) if e.raw_os_error() == Some(ERROR_NOT_SAME_DEVICE) => {
            copy(src, &dst)?;
            if let Err(e) = remove_path(src) {
                crate::log!("drop: copied but could not remove {}: {e}", src.display());
            }
            Ok(dst)
        }
        Err(e) => Err(e),
    }
}

/// `name`, or the first free `name (2).ext` / `name (2)` in `dir`.
fn unique(dir: &Path, name: &OsStr, is_dir: bool) -> PathBuf {
    let candidate = dir.join(name);
    if !candidate.exists() {
        return candidate;
    }
    let name = name.to_string_lossy();
    // Explorer splits a file at its last dot and leaves folders whole, so a
    // folder called "notes.v2" becomes "notes.v2 (2)".
    let (stem, ext) = if is_dir {
        (name.as_ref(), None)
    } else {
        match name.rfind('.') {
            Some(i) if i > 0 => (&name[..i], Some(&name[i + 1..])),
            _ => (name.as_ref(), None),
        }
    };
    for n in 2..1000 {
        let candidate = match ext {
            Some(e) => dir.join(format!("{stem} ({n}).{e}")),
            None => dir.join(format!("{stem} ({n})")),
        };
        if !candidate.exists() {
            return candidate;
        }
    }
    dir.join(name.as_ref())
}

fn copy(src: &Path, dst: &Path) -> std::io::Result<()> {
    if src.is_dir() {
        std::fs::create_dir_all(dst)?;
        for entry in std::fs::read_dir(src)? {
            let entry = entry?;
            copy(&entry.path(), &dst.join(entry.file_name()))?;
        }
        Ok(())
    } else {
        std::fs::copy(src, dst).map(|_| ())
    }
}

fn remove_path(path: &Path) -> std::io::Result<()> {
    if path.is_dir() {
        std::fs::remove_dir_all(path)
    } else {
        std::fs::remove_file(path)
    }
}
