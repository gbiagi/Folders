//! Autostart through `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`.
//!
//! Controlled by `"autostart": true` in `config.json` and applied at startup;
//! the tray menu toggles the same value at runtime.

use windows::core::{w, PCWSTR};
use windows::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER,
    KEY_SET_VALUE, REG_SZ,
};

const RUN_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const VALUE: PCWSTR = w!("Folders");

pub fn apply(enabled: bool) {
    unsafe {
        let mut key = HKEY(std::ptr::null_mut());
        if RegOpenKeyExW(HKEY_CURRENT_USER, RUN_KEY, 0, KEY_SET_VALUE, &mut key).0 != 0 {
            crate::log!("autostart: could not open the Run key");
            return;
        }

        if enabled {
            match std::env::current_exe() {
                Ok(exe) => {
                    let cmd = format!("\"{}\"", exe.display());
                    let bytes: Vec<u8> = cmd
                        .encode_utf16()
                        .chain(std::iter::once(0u16))
                        .flat_map(|u| u.to_le_bytes())
                        .collect();
                    let rc = RegSetValueExW(key, VALUE, 0, REG_SZ, Some(&bytes));
                    crate::log!("autostart: enabled ({cmd}), rc={}", rc.0);
                }
                Err(e) => crate::log!("autostart: cannot resolve the exe path: {e}"),
            }
        } else {
            let _ = RegDeleteValueW(key, VALUE);
            crate::log!("autostart: disabled");
        }

        let _ = RegCloseKey(key);
    }
}
