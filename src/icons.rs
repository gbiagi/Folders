//! Shell icon extraction (48 px "extra large" icon, with a 32 px fallback).

use std::path::Path;

use windows::core::PCWSTR;
use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_NORMAL;
use windows::Win32::UI::Controls::{IImageList, ILD_TRANSPARENT};
use windows::Win32::UI::Shell::{
    SHGetFileInfoW, SHGetImageList, SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON, SHGFI_SYSICONINDEX,
    SHIL_EXTRALARGE,
};

use crate::util;

/// Returns an HICON as `isize` (0 when the shell has no icon for the path).
pub fn for_path(path: &Path) -> isize {
    unsafe {
        let w = util::wide(path.as_os_str());
        let mut info = SHFILEINFOW::default();
        let ok = SHGetFileInfoW(
            PCWSTR(w.as_ptr()),
            FILE_ATTRIBUTE_NORMAL,
            Some(&mut info),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_SYSICONINDEX,
        );
        if ok != 0 {
            if let Ok(list) = SHGetImageList::<IImageList>(SHIL_EXTRALARGE as i32) {
                if let Ok(hicon) = list.GetIcon(info.iIcon, ILD_TRANSPARENT.0 as u32) {
                    return hicon.0 as isize;
                }
            }
        }

        let mut info = SHFILEINFOW::default();
        let ok = SHGetFileInfoW(
            PCWSTR(w.as_ptr()),
            FILE_ATTRIBUTE_NORMAL,
            Some(&mut info),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_LARGEICON,
        );
        if ok != 0 {
            return info.hIcon.0 as isize;
        }
        0
    }
}
