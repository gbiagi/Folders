use std::ffi::OsStr;

pub fn wide(s: &OsStr) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    s.encode_wide().chain(std::iter::once(0)).collect()
}

pub fn wide_str(s: &str) -> Vec<u16> {
    wide(OsStr::new(s))
}

/// Local app data folder for caches and config, created on demand.
pub fn appdata_dir() -> std::path::PathBuf {
    let base = std::env::var("APPDATA").unwrap_or_else(|_| ".".into());
    let p = std::path::PathBuf::from(base).join("Folders");
    let _ = std::fs::create_dir_all(&p);
    p
}
