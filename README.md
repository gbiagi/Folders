# Folders

Desktop groups for Windows. Your shortcuts stop covering the wallpaper: each
group becomes a tab attached to a screen edge, and the group's panel only
appears while you are using it.

![Three tabs on the right edge, Tools panel open](docs/groups-desktop.png)

Status: **phase 1** — real groups, tabs, panels, icons and launching work.
Create/rename/reorder, drag & drop, tray and autostart are still ahead.

## How it works

- **Groups are real folders.** Every subfolder of the groups root becomes a
  group; the panel lists what is inside. Nothing is hidden inside the app, so
  uninstalling loses nothing and you can manage the same folders in Explorer.
- The root defaults to `%USERPROFILE%\Groups` and is created on first run. It is
  deliberately outside `%USERPROFILE%\Desktop` so the groups never show up as
  desktop icons.
- Every group gets a **tab** (`38 × 116 px`) on its edge. Several groups on the
  same edge stack vertically with `slot` order.
- Hovering a tab opens that group's **panel** next to it; leaving the tab and
  the panel hides it again after 300 ms. Only one panel is open at a time.
- Clicking an icon launches it with `ShellExecuteEx` (`.lnk` files, `.url`,
  `.exe`, folders, documents).
- Tabs and panels are **children of the desktop** (`Progman` or the `WorkerW`
  that hosts `SHELLDLL_DefView`), so they sit above the wallpaper and desktop
  icons but below normal windows. They never float over games or fullscreen
  video.

![Panel detail](docs/groups-panel.png)

## Run

```powershell
cargo run --release
```

or, if `cargo` is not on PATH:

```powershell
& "$env:USERPROFILE\.cargo\bin\cargo.exe" run --release
```

The release binary is a GUI app (no console). Set `FOLDERS_LOG=1` to append
diagnostics to `%APPDATA%\Folders\folders.log`, and `FOLDERS_DEBUG=1` for more
detail. Only one instance runs; a second one exits immediately.

## Using it

| Action | Result |
|---|---|
| Hover a tab | Opens that group's panel |
| Move away | Panel hides after ~300 ms |
| Click a tab | Toggles the panel |
| Click an icon | Launches it |
| `Ctrl+Alt+Space` | Toggle the first group |
| `Ctrl+Alt+H` | Hide all panels |
| `Ctrl+Alt+Q` | Quit (no tray icon yet) |

The desktop is not hijacked: the normal icons stay where they are, and tabs are
only visible while the desktop is showing. Press `Win+D` to get to them, exactly
like any other desktop content.

## Configuration

`%APPDATA%\Folders\config.json`, regenerated on every start:

```json
{
  "root": "C:\\Users\\me\\Groups",
  "default_edge": "right",
  "groups": [
    { "folder": "Games", "edge": "right", "slot": 0 },
    { "folder": "Tools", "edge": "right", "slot": 1 },
    { "folder": "Work",  "edge": "right", "slot": 2 }
  ]
}
```

- `root` — folder whose subfolders are the groups.
- `default_edge` — `right` | `left` | `bottom` | `top`, used for new groups.
- `groups[]` — `folder` name plus its anchor. `edge`/`slot` are filled in
  automatically; edit them by hand to move a group to another edge. Two groups
  on the same edge with different slots stack along it.

The files in a group are re-scanned when its folder changes on disk (mtime
check on hover) and at least once per process start. Hidden entries are
skipped; `.lnk` and `.url` extensions are trimmed like the desktop does.
Group **folders** are only discovered at startup for now.

## Performance

Measured on Windows 10 22H2, three groups:

| Metric | Value |
|---|---|
| Binary | ~235 KB |
| Working set | ~17 MB (~6 MB private) |
| Idle CPU over 10 s | 0.000 s |
| Threads / handles | 6 / ~311 |

There is no render loop, no polling of the mouse and no global hooks: paint
only happens on `WM_PAINT`, hover state comes from per-window `WM_MOUSEMOVE`.
The single timer is a 2 s watchdog that checks whether the desktop host moved.

## Limitations

- Windows must show the desktop (`Win+D`) for the tabs to be visible. That is
  the price of not being a topmost overlay.
- Placement uses the primary monitor work area; multi-monitor anchors are still
  on the roadmap.
- No drag & drop, context menu, renaming, reordering or icon cache on disk yet.
- A folder created while the app is running appears after a restart.
- Icons come from the shell image list at 48 px (32 px fallback); per-monitor
  DPI scaling for the panel is basic.

## Roadmap

| Phase | Content |
|---|---|
| ✅ 0 | Prove that a window can live on the desktop (Win+D, explorer restart) |
| ✅ 1 | Groups from a root folder, per-group tabs and panels, icon grid, launch |
| 2 | Create/rename/reorder groups, drag & drop, shell context menu, tray, autostart |
| 3 | Optional "hide desktop icons" mode with a guaranteed restore |
| 4 | One group per screen area, each with its own anchor; Direct2D icons |

## Development notes

- Build: `cargo build --release`. Release profile is `lto = "fat"`,
  `codegen-units = 1`, `panic = "abort"`, `opt-level = "s"`, `strip = true`.
- A window cannot be created directly as `WS_CHILD` of a shell-owned parent
  (`ERROR_MOD_NOT_FOUND`). Create it as `WS_POPUP`, `SetParent` it, then swap the
  styles (see `desktop::attach`).
- Coordinates are converted with `ClientToScreen(parent)`: `Progman`'s client
  origin is not `(0,0)` on multi-monitor setups.
- The z-order must be fixed **after** showing a child: `SetWindowPos(HWND_TOP)`
  on a hidden window does not carry over to the visible state.
- `SHELLDLL_DefView` moves between `Progman` and a top-level `WorkerW` (Win+D,
  wallpaper changes), so the 2 s watchdog compares the current host with the one
  we attached to and rebuilds the windows when it differs.
