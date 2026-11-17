//! Small GDI drawing helpers. Everything is cached or created per paint; there
//! is no render loop, we only draw when Windows asks.

use windows::Win32::Foundation::{COLORREF, RECT, SIZE};
use windows::Win32::Graphics::Gdi::{
    CreateFontW, CreateSolidBrush, DeleteObject, DrawTextW, FillRect, GetTextExtentPoint32W,
    RoundRect, SelectObject, SetBkMode, SetTextColor, TextOutW, CLEARTYPE_QUALITY,
    CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DRAW_TEXT_FORMAT, DT_NOPREFIX, DT_TOP, HDC, HFONT,
    HGDIOBJ, OUT_DEFAULT_PRECIS, TRANSPARENT,
};
use windows::Win32::UI::WindowsAndMessaging::{DrawIconEx, DI_NORMAL, HICON};

pub fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    COLORREF((r as u32) | ((g as u32) << 8) | ((b as u32) << 16))
}

pub fn fill(hdc: HDC, rc: &RECT, c: COLORREF) {
    unsafe {
        let b = CreateSolidBrush(c);
        FillRect(hdc, rc, b);
        let _ = DeleteObject(HGDIOBJ(b.0));
    }
}

pub fn round_fill(hdc: HDC, rc: &RECT, radius: i32, c: COLORREF) {
    unsafe {
        let b = CreateSolidBrush(c);
        let old = SelectObject(hdc, HGDIOBJ(b.0));
        let _ = RoundRect(
            hdc,
            rc.left,
            rc.top,
            rc.right,
            rc.bottom,
            radius * 2,
            radius * 2,
        );
        SelectObject(hdc, old);
        let _ = DeleteObject(HGDIOBJ(b.0));
    }
}

pub fn font(px: i32, weight: i32, face: &str, escapement: i32) -> HFONT {
    let name = crate::util::wide_str(face);
    unsafe {
        CreateFontW(
            -px,
            0,
            escapement,
            escapement,
            weight,
            0,
            0,
            0,
            DEFAULT_CHARSET.0 as u32,
            OUT_DEFAULT_PRECIS.0 as u32,
            CLIP_DEFAULT_PRECIS.0 as u32,
            CLEARTYPE_QUALITY.0 as u32,
            0,
            windows::core::PCWSTR(name.as_ptr()),
        )
    }
}

pub fn text_at(hdc: HDC, s: &str, x: i32, y: i32, color: COLORREF) {
    let mut buf: Vec<u16> = s.encode_utf16().collect();
    unsafe {
        SetBkMode(hdc, TRANSPARENT);
        SetTextColor(hdc, color);
        let _ = TextOutW(hdc, x, y, &buf);
    }
    let _ = &mut buf;
}

pub fn text_in(hdc: HDC, s: &str, rc: &mut RECT, color: COLORREF, flags: DRAW_TEXT_FORMAT) {
    let mut buf: Vec<u16> = s.encode_utf16().collect();
    unsafe {
        SetBkMode(hdc, TRANSPARENT);
        SetTextColor(hdc, color);
        let _ = DrawTextW(hdc, &mut buf, rc as *mut RECT, flags | DT_TOP | DT_NOPREFIX);
    }
}

/// Width of `s` in the currently selected font, for the rotated tab labels.
pub fn text_len(hdc: HDC, s: &str) -> i32 {
    let buf: Vec<u16> = s.encode_utf16().collect();
    let mut size = SIZE::default();
    unsafe {
        let _ = GetTextExtentPoint32W(hdc, &buf, &mut size);
    }
    size.cx
}

pub fn icon(hdc: HDC, hicon: isize, x: i32, y: i32, size: i32) {
    if hicon == 0 {
        return;
    }
    unsafe {
        let _ = DrawIconEx(
            hdc,
            x,
            y,
            HICON(hicon as *mut std::ffi::c_void),
            size,
            size,
            0,
            None,
            DI_NORMAL,
        );
    }
}

pub fn with_font<F: FnOnce()>(hdc: HDC, f: HFONT, body: F) {
    unsafe {
        let old = SelectObject(hdc, HGDIOBJ(f.0));
        body();
        SelectObject(hdc, old);
        let _ = DeleteObject(HGDIOBJ(f.0));
    }
}

/// Palette used for tabs, indexed by slot so groups on the same edge differ.
pub const ACCENTS: [COLORREF; 6] = [
    COLORREF(0x00F06C7C), // violet-blue  #7C6CF0 in BGR
    COLORREF(0x00C08A3D), // teal-ish
    COLORREF(0x0068A0E0), // orange
    COLORREF(0x005A8FE8), // amber
    COLORREF(0x007C6FD0), // pink
    COLORREF(0x0070B367), // green
];

pub fn accent(slot: usize) -> COLORREF {
    ACCENTS[slot % ACCENTS.len()]
}
