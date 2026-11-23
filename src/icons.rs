//! Shell icon extraction. The largest image list the shell exposes is used, so
//! the panel can draw a crisp icon at any display scaling (DrawIconEx shrinks
//! it to the cell's target size, which is `44 px` at 100 % and more above).

use std::path::Path;

use windows::core::PCWSTR;
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, DeleteDC, DeleteObject, GetDIBits, GetObjectW, SelectObject, BITMAP,
    BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP, HGDIOBJ,
};
use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_NORMAL;
use windows::Win32::UI::Controls::{IImageList, ILD_TRANSPARENT};
use windows::Win32::UI::Shell::{
    SHGetFileInfoW, SHGetImageList, SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON, SHGFI_SYSICONINDEX,
    SHIL_EXTRALARGE, SHIL_JUMBO,
};
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, HICON, ICONINFO};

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
            // 256 px first: it is the only source large enough for a 150 % or
            // 200 % display without visible resampling. Legacy icons are not:
            // the shell pads their 48 px bitmap into the corner of the 256 px
            // canvas, and drawing that one scaled looks like a tiny icon, so
            // those entries are rejected in favour of the extra-large list.
            for size in [SHIL_JUMBO, SHIL_EXTRALARGE] {
                if let Ok(list) = SHGetImageList::<IImageList>(size as i32) {
                    if let Ok(hicon) = list.GetIcon(info.iIcon, ILD_TRANSPARENT.0 as u32) {
                        if size != SHIL_JUMBO || fills_canvas(hicon) {
                            return hicon.0 as isize;
                        }
                        let _ = DestroyIcon(hicon);
                    }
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

/// True when the icon's artwork reaches its outer half.
///
/// The shell builds the jumbo image list from whatever an app ships; for icons
/// with no 256 px frame it stores the 48 px bitmap in the top-left corner of a
/// 256 px transparent canvas (and correctly stretches it for the 48 px list).
/// Magnified to the cell that reads as a small icon with a lot of empty space,
/// so such a jumbo icon is skipped. An icon with no alpha at all cannot be
/// judged this way and is kept.
unsafe fn fills_canvas(hicon: HICON) -> bool {
    let mut info = ICONINFO::default();
    if GetIconInfo(hicon, &mut info).is_err() || info.hbmColor.is_invalid() {
        return true;
    }

    let mut bm = BITMAP::default();
    let got = GetObjectW(
        HGDIOBJ(info.hbmColor.0),
        std::mem::size_of::<BITMAP>() as i32,
        Some(&mut bm as *mut _ as *mut std::ffi::c_void),
    );
    let keep = got == 0
        || bm.bmWidth < 64
        || bm.bmHeight < 64
        || reaches_outside(info.hbmColor, bm.bmWidth, bm.bmHeight);

    // The bitmaps returned by GetIconInfo belong to the caller.
    let _ = DeleteObject(HGDIOBJ(info.hbmColor.0));
    let _ = DeleteObject(HGDIOBJ(info.hbmMask.0));
    keep
}

unsafe fn reaches_outside(hbm: HBITMAP, w: i32, h: i32) -> bool {
    let hdc = CreateCompatibleDC(None);
    if hdc.is_invalid() {
        return true;
    }
    let old = SelectObject(hdc, HGDIOBJ(hbm.0));
    let mut bmi = BITMAPINFO::default();
    bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    bmi.bmiHeader.biWidth = w;
    bmi.bmiHeader.biHeight = -h; // top-down
    bmi.bmiHeader.biPlanes = 1;
    bmi.bmiHeader.biBitCount = 32;
    bmi.bmiHeader.biCompression = BI_RGB.0;
    let mut buf = vec![0u8; (w * h * 4) as usize];
    let rows = GetDIBits(
        hdc,
        hbm,
        0,
        h as u32,
        Some(buf.as_mut_ptr() as *mut std::ffi::c_void),
        &mut bmi,
        DIB_RGB_COLORS,
    );
    SelectObject(hdc, old);
    let _ = DeleteDC(hdc);
    if rows == 0 {
        return true;
    }

    let (half_w, half_h) = (w / 2, h / 2);
    let (mut painted, mut outside) = (false, false);
    for y in 0..h {
        for x in 0..w {
            if buf[((y * w + x) * 4 + 3) as usize] > 8 {
                painted = true;
                if x >= half_w || y >= half_h {
                    outside = true;
                    break;
                }
            }
        }
        if outside {
            break;
        }
    }
    !painted || outside
}
