# Folders

Desktop groups for Windows: your desktop folders become tabs that stay hidden
until you need them.

Status: **phase 0 spike** — it validates the risky part (living on the Windows
desktop), not the product yet.

## What works right now

- A panel is attached to the desktop window tree (`Progman`), so it draws above
  the wallpaper and above the desktop icons, and stays behind normal windows.
- A 2 px invisible strip on the right edge of the screen reveals the panel on
  hover. Moving away hides it again. No polling, no global mouse hook.
- `Ctrl+Alt+Space` toggles the panel, `Ctrl+Alt+Q` quits (no tray icon yet).
- Measured: ~10 MB working set, ~0 % idle CPU, ~0.7 s from launch to first
  window (console startup included).

## Run

```powershell
cargo run --release
```

or, if `cargo` is not on PATH:

```powershell
& "$env:USERPROFILE\.cargo\bin\cargo.exe" run --release
```

The app is a console program on purpose: it prints what it attached to and any
Win32 error.

## Test it

1. Move the cursor to the **right edge** of the screen, vertically centred.
   The panel should slide in from the edge.
2. Move away. After ~260 ms it hides.
3. Press `Win+D` (or show the desktop). The panel must stay on the desktop,
   above the icons.
4. Open/maximize any window: the panel must be covered by it.
5. `Ctrl+Alt+Space`, then `Ctrl+Alt+Q`.

## Change the edge

`src/config.rs`:

```rust
pub const EDGE: Edge = Edge::Right; // Right | Left | Bottom | Top
pub const STRIP_LENGTH: i32 = 320;  // length of the hot strip
```

The `Bottom` edge sits just above the taskbar, which is why the first test uses
the right edge.

## Where this is going

| Phase | Content |
|---|---|
| 1 | Real groups: scan a root folder, tabs, icons, icon cache |
| 2 | Create/rename/reorder groups, drag & drop, launch, shell menu, tray, autostart |
| 3 | Optional "hide desktop icons" mode with a guaranteed restore |
| 4 | One floating group per screen area, each with its own anchor |

Groups will be **real folders** (default: subfolders of `%USERPROFILE%\Desktop`),
so nothing is hidden inside the app and uninstalling loses nothing.

## Notes for the next phase

- The panel is a `WS_POPUP` window that is `SetParent`-ed to `Progman` and then
  given `WS_CHILD`. Creating it directly as a `WS_CHILD` of a foreign process
  fails with `ERROR_MOD_NOT_FOUND`.
- Coordinates are converted from screen space to parent-client space with
  `ClientToScreen(parent)`; `Progman` starts at `(-1440,-1025)` on multi-monitor
  setups, so this subtraction is required.
- `HWND_TOP` inside `Progman` puts the panel above `SHELLDLL_DefView` (verified
  by walking the child z-order).
- The panel is a layered window (`LWA_ALPHA`) with a rounded window region.
  Direct2D replaces this in phase 1 for per-pixel alpha and cached icon blits.
- If `explorer.exe` restarts, the panel dies with it; `panel::ensure()` recreates
  it on the next hover because it checks `IsWindow` first.
