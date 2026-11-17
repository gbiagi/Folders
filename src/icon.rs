//! The notification-area icon, drawn in code so the build stays a single file.
//!
//! A 32 px rounded square with the three tab bars of the palette, supersampled
//! 4x for smooth edges and handed to Windows as a 32 bpp DIB with alpha. Swap
//! this for a designed `.ico` later without touching the tray code.

use std::ffi::c_void;
use std::ptr::null_mut;

use windows::Win32::Foundation::{BOOL, HANDLE};
use windows::Win32::Graphics::Gdi::{
    CreateBitmap, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HGDIOBJ,
};
use windows::Win32::UI::WindowsAndMessaging::{CreateIconIndirect, HICON, ICONINFO};

const N: usize = 32;
const SS: usize = 4;

/// Build the process icon. `None` means the shell refused the bitmap.
pub fn app_icon() -> Option<HICON> {
    let pixels = render();
    unsafe { build(pixels) }
}

unsafe fn build(pixels: Vec<[u8; 4]>) -> Option<HICON> {
    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: N as i32,
            biHeight: -(N as i32), // top-down rows
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };

    let dc = CreateCompatibleDC(None);
    let mut bits: *mut c_void = null_mut();
    let color = CreateDIBSection(dc, &bmi, DIB_RGB_COLORS, &mut bits, HANDLE::default(), 0).ok()?;
    if bits.is_null() || color.0.is_null() {
        let _ = DeleteDC(dc);
        return None;
    }
    let dst = std::slice::from_raw_parts_mut(bits as *mut u8, N * N * 4);
    for (i, px) in pixels.iter().enumerate() {
        dst[i * 4..i * 4 + 4].copy_from_slice(px);
    }
    let _ = DeleteDC(dc);

    // The 1bpp mask is unused when the colour bitmap carries alpha, but
    // CreateIconIndirect still requires one; all zeroes means "opaque".
    let mask_bits = [0u8; N * N / 8];
    let mask = CreateBitmap(
        N as i32,
        N as i32,
        1,
        1,
        Some(mask_bits.as_ptr() as *const c_void),
    );
    if mask.0.is_null() {
        let _ = DeleteObject(HGDIOBJ(color.0));
        return None;
    }

    let info = ICONINFO {
        fIcon: BOOL(1),
        xHotspot: 0,
        yHotspot: 0,
        hbmMask: mask,
        hbmColor: color,
    };
    let icon = CreateIconIndirect(&info).ok();

    let _ = DeleteObject(HGDIOBJ(mask.0));
    let _ = DeleteObject(HGDIOBJ(color.0));
    icon
}

fn render() -> Vec<[u8; 4]> {
    let mut out = vec![[0u8; 4]; N * N];
    for j in 0..N {
        for i in 0..N {
            let mut acc = [0.0f32; 4]; // premultiplied rgb + alpha

            for sy in 0..SS {
                for sx in 0..SS {
                    let x = i as f32 + (sx as f32 + 0.5) / SS as f32;
                    let y = j as f32 + (sy as f32 + 0.5) / SS as f32;
                    let c = sample(x, y);
                    acc[0] += c[0] * c[3];
                    acc[1] += c[1] * c[3];
                    acc[2] += c[2] * c[3];
                    acc[3] += c[3];
                }
            }

            let samples = (SS * SS) as f32;
            let alpha = acc[3] / samples;
            let (r, g, b) = if acc[3] > 0.0 {
                (acc[0] / acc[3], acc[1] / acc[3], acc[2] / acc[3])
            } else {
                (0.0, 0.0, 0.0)
            };
            out[j * N + i] = [
                (b * 255.0).round() as u8,
                (g * 255.0).round() as u8,
                (r * 255.0).round() as u8,
                (alpha * 255.0).round() as u8,
            ];
        }
    }
    out
}

/// Colour of the icon at a point, in 32 px coordinates, straight alpha.
fn sample(x: f32, y: f32) -> [f32; 4] {
    if !in_round(x, y, 0.75, 0.75, 31.25, 31.25, 7.0) {
        return [0.0; 4];
    }

    let mut c = [0.122, 0.122, 0.149, 1.0]; // #1F1F26 background
    const BARS: [(f32, [f32; 3]); 3] = [
        (9.0, [0.486, 0.424, 0.941]),  // #7C6CF0
        (15.0, [0.224, 0.722, 0.627]), // #39B8A0
        (21.0, [0.910, 0.698, 0.239]), // #E8B23D
    ];
    for (top, col) in BARS {
        if in_round(x, y, 8.0, top, 24.0, top + 4.0, 2.0) {
            c = [col[0], col[1], col[2], 1.0];
        }
    }
    c
}

fn in_round(x: f32, y: f32, l: f32, t: f32, r: f32, b: f32, radius: f32) -> bool {
    if x < l || x > r || y < t || y > b {
        return false;
    }
    let cx = x.clamp(l + radius, r - radius);
    let cy = y.clamp(t + radius, b - radius);
    let (dx, dy) = (x - cx, y - cy);
    dx * dx + dy * dy <= radius * radius
}
