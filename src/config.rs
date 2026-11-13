//! Anchor configuration for the spike.
//!
//! Change `EDGE` and rebuild to move the trigger to another side of the
//! screen. Once the interaction is validated this becomes per-group config
//! (each group gets its own edge/anchor).

use std::ffi::c_void;
use windows::Win32::Foundation::RECT;
use windows::Win32::UI::WindowsAndMessaging::{
    SystemParametersInfoW, SPI_GETWORKAREA, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[allow(dead_code)] // every variant is used by configuration, one at a time
pub enum Edge {
    Right,
    Bottom,
    Left,
    Top,
}

/// First test: right edge, clear of the taskbar.
pub const EDGE: Edge = Edge::Right;

/// Width (or height) of the invisible trigger strip in px.
pub const STRIP_THICKNESS: i32 = 2;
/// Length of the trigger strip in px.
pub const STRIP_LENGTH: i32 = 320;

pub fn work_area() -> RECT {
    let mut r = RECT::default();
    unsafe {
        let _ = SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some(&mut r as *mut RECT as *mut c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
    }
    r
}

/// Invisible hover strip, in screen coordinates.
pub fn strip_rect() -> RECT {
    let wa = work_area();
    let w = wa.right - wa.left;
    let h = wa.bottom - wa.top;
    let t = STRIP_THICKNESS;

    match EDGE {
        Edge::Right => RECT {
            left: wa.right - t,
            top: wa.top + (h - STRIP_LENGTH) / 2,
            right: wa.right,
            bottom: wa.top + (h + STRIP_LENGTH) / 2,
        },
        Edge::Left => RECT {
            left: wa.left,
            top: wa.top + (h - STRIP_LENGTH) / 2,
            right: wa.left + t,
            bottom: wa.top + (h + STRIP_LENGTH) / 2,
        },
        Edge::Bottom => RECT {
            left: wa.left + (w - STRIP_LENGTH) / 2,
            top: wa.bottom - t,
            right: wa.left + (w + STRIP_LENGTH) / 2,
            bottom: wa.bottom,
        },
        Edge::Top => RECT {
            left: wa.left + (w - STRIP_LENGTH) / 2,
            top: wa.top,
            right: wa.left + (w + STRIP_LENGTH) / 2,
            bottom: wa.top + t,
        },
    }
}

/// Where the expanded panel sits when open, in screen coordinates.
pub fn panel_rect() -> RECT {
    let wa = work_area();
    let w = wa.right - wa.left;
    let h = wa.bottom - wa.top;

    match EDGE {
        Edge::Right => {
            let pw = 430.min(w - 40);
            let ph = 540.min(h - 80);
            RECT {
                left: wa.right - pw,
                top: wa.top + (h - ph) / 2,
                right: wa.right,
                bottom: wa.top + (h + ph) / 2,
            }
        }
        Edge::Left => {
            let pw = 430.min(w - 40);
            let ph = 540.min(h - 80);
            RECT {
                left: wa.left,
                top: wa.top + (h - ph) / 2,
                right: wa.left + pw,
                bottom: wa.top + (h + ph) / 2,
            }
        }
        Edge::Bottom => {
            let pw = 640.min(w - 40);
            let ph = 400.min(h - 80);
            RECT {
                left: wa.left + (w - pw) / 2,
                top: wa.bottom - ph - 6,
                right: wa.left + (w + pw) / 2,
                bottom: wa.bottom - 6,
            }
        }
        Edge::Top => {
            let pw = 640.min(w - 40);
            let ph = 400.min(h - 80);
            RECT {
                left: wa.left + (w - pw) / 2,
                top: wa.top + 6,
                right: wa.left + (w + pw) / 2,
                bottom: wa.top + ph + 6,
            }
        }
    }
}

pub fn panel_dir() -> &'static str {
    match EDGE {
        Edge::Right => "right",
        Edge::Left => "left",
        Edge::Bottom => "bottom",
        Edge::Top => "top",
    }
}
