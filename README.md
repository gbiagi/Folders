# Folders

Desktop groups for Windows. Your shortcuts stop covering the wallpaper: each
group becomes a tab attached to a screen edge (or placed anywhere you like), and
the group's panel only appears while you are using it.

![Tabs on the desktop: rounded, pill-shaped and docked](docs/groups-desktop.jpg)

Status: **phase 10 complete** — groups, tabs, panels, icons and launching work;
every tab can be edited (name, colour, opacity, shape, font, size, weight, label
position), reordered and dragged anywhere on any display, a panel's grid can be
widened or narrowed by hand, a group can be deleted after a confirmation (its
folder goes to the Recycle Bin), right-clicking an icon gives a small file menu,
the open panel has a button that opens its folder in Explorer, desktop icons can
be dropped onto a tab, and a tray icon carries the global actions and the
autostart switch. Every display keeps its own layout and its own scaling: tab and
panel measurements, fonts and icons follow the screen's DPI. Dragging icons
*between* groups, and the full shell extension menu with third-party entries,
remain out of scope. It ships as a single portable exe — see
[Packaging](#packaging).

## How it works

- **Groups are real folders.** Every subfolder of the groups root becomes a
  group; the panel lists what is inside. Nothing is hidden inside the app, so
  uninstalling loses nothing and you can manage the same folders in Explorer.
- The root defaults to `%USERPROFILE%\Groups` and is created on first run. It is
  deliberately outside `%USERPROFILE%\Desktop` so the groups never show up as
  desktop icons.
- Every group gets a **tab** (`116 × 38` logical px at 96 dpi). Vertical tabs on
  the left and right edges are `38 × 116`; top and bottom tabs stay horizontal.
  Several groups on the same edge stack along it in `slot` order; a tab can also
  be dragged anywhere on the screen and stays exactly there (`anchor` in the
  config).
- A free tab is **horizontal by default**. Dropped against the left or right
  work-area edge it snaps flush and stands **vertical**; dragged away from the
  edge it turns horizontal again. The orientation is derived from the stored
  anchor when the tab is painted, so nothing is polled or tracked.
- **Every display keeps its own layout.** Tabs and panels use their monitor's
  work area, so dock stacks, free positions and panels stay on the screen they
  belong to and respect that screen's taskbar. Layout is re-read on
  `WM_DISPLAYCHANGE` and when the taskbar moves; nothing is polled.
- **Tabs and panels follow the display's scaling.** All sizes are authored for
  96 dpi and multiplied by each screen's effective DPI, so a 100 % screen gets a
  116 × 38 tab and a 150 % screen gets a 174 × 57 one: fonts, icon cells, padding,
  corner radii and the folder arrow grow with it. Icons are taken from the
  shell's 256 px image list and drawn at the cell size, so they stay sharp on a
  scaled display. Re-layout happens on `WM_DPICHANGED`, without polling.
- Tabs can be recoloured and their collapsed opacity adjusted per group from the
  **Edit** window.
- The same window **restyles the tab**: square, rounded or pill corners, four font
  families, 9–18 px text, bold or regular, and the name pinned to the start, the
  centre or the end of the tab. Overrides live in `style` and cost nothing at
  runtime: the silhouette is a window region and the font is created per paint.
- A **tray icon** shows that Folders is running and carries the few global
  actions (new group, show the first group, hide all panels, start with Windows,
  exit). Left click toggles the first group, right click opens the menu.
- Hovering a tab opens that group's **panel** next to it; leaving the tab and
  the panel hides it again after 300 ms. Only one panel is open at a time. A
  free tab opens its panel towards whichever side has more room.
- **The panel's grid can be resized.** A short bar on the panel's outer edge is
  a drag handle: pull it outward for more icons per row, inward for fewer (one
  to twelve columns). The icons reflow while the button is down and the width is
  remembered per group in `cols`, so a group of eight can sit on a single row.
  Top and bottom panels grow from their centre and have a handle on both ends.
  Nothing is polled: the handle is hit-tested from `WM_MOUSEMOVE` and the cursor
  only changes over those few pixels.
- Clicking an icon launches it with `ShellExecuteEx` (`.lnk` files, `.url`,
  `.exe`, folders, documents).
- **Right-clicking an icon opens a small item menu:** *Open*, *Run as
  administrator* (for `.exe`, `.com`, `.bat`, `.cmd`, `.msi` and shortcuts),
  *Open with...*, *Show in Explorer* and *Properties*. The panel stays open
  while the menu is up and closes once an entry runs. This is an app-owned menu,
  not the full shell extension menu: entries added by installed programs
  (7-Zip, Git, antivirus...) are not listed.
- **The open panel has a folder button** at the end of its title line: a small
  arrow pointing up and to the right. One click opens the group's folder in
  Explorer, so moving files around or copying paths does not need a second trip
  through the desktop. The cursor turns into a hand over it.
- **Deleting a group asks first.** Right-click a tab and choose *Delete group...*:
  the confirmation names the group, counts what is inside and shows the exact
  path. *Delete* sends the folder and everything in it to the Windows **Recycle
  Bin**, so it can be restored from there; *Cancel* changes nothing. Only a direct
  child of the groups root can be removed. Esc, Enter and Alt+F4 all count as
  Cancel, so a stray keypress can never destroy a group.
- **Dragging a desktop icon onto a tab moves it into that group.** The tab draws
  an accent frame and opens its panel while the file hovers over it; releasing
  moves the file into the group's folder, so it leaves the desktop and appears in
  the panel. A name already taken becomes `name (2).ext`, like Explorer. Items
  with no file behind them (Recycle Bin, This PC) are refused with the "no entry"
  cursor. The tab is an OLE drop target, so there is no polling and no hook.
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
diagnostics to `folders.log` beside the config (`%APPDATA%\Folders`, or the exe's
folder in portable mode), and `FOLDERS_DEBUG=1` for more detail. Only one
instance runs; a second one exits immediately.

## Using it

| Action | Result |
|---|---|
| Hover a tab | Opens that group's panel |
| Move away | Panel hides after ~300 ms |
| Click a tab | Toggles the panel |
| Click an icon | Launches it |
| Right-click an icon | Item menu: Open, Run as administrator, Open with..., Show in Explorer, Properties |
| Click the folder button in an open panel | Opens the group's folder in Explorer |
| Drag a panel's outer edge | Widens or narrows the icon grid (1–12 columns) |
| Drag a desktop icon onto a tab | Moves the file into that group |
| Drag a tab | Moves the group to a free position; the left/right edge makes it vertical |
| Right-click a tab | Group menu (see below) |
| Right-click a tab → Delete group... | Confirms, then moves the group's folder to the Recycle Bin |
| `Ctrl+Alt+Space` | Toggle the first group |
| `Ctrl+Alt+H` | Hide all panels |
| `Ctrl+Alt+Q` | Quit |
| Left-click the tray icon | Toggle the first group |
| Right-click the tray icon | Tray menu (see below) |

**Tab menu** (right-click a tab):

| Item | Result |
|---|---|
| New group... | Prompts for a name, creates the folder and a tab for it |
| Edit... | Opens the editor: rename, collapsed opacity, tab colour, shape and typography |
| Move up / Move down | Swaps the tab with its neighbour on the same edge |
| Dock right / left / top / bottom | Puts the tab back on an edge, in slot order |
| Delete group... | Asks for confirmation, then sends the group's folder to the Recycle Bin |

![Tab menu over the Work panel](docs/groups-menu.png)

**Icon menu** (right-click an icon in an open panel):

| Item | Result |
|---|---|
| Open | Launches the item with its default program |
| Run as administrator | UAC prompt, then starts it elevated; greyed out for things the shell cannot start |
| Open with... | Windows' own "Open with" chooser |
| Show in Explorer | Opens the containing folder with the item selected |
| Properties | The item's standard properties sheet |

Folders get only *Open*, *Show in Explorer* and *Properties*, as in Explorer's
menu for a directory.

**Edit window** — the name is validated like the new-group prompt (and re-opens
with the reason if it is rejected), the slider sets the opacity of the collapsed
tab (30–100 %), and the swatches pick the tab colour. *Automatic* keeps the colour
the slot palette assigns, and the preview chip always shows the current result.

The right half shapes the tab itself: **Shape** (`Square`, `Rounded`, `Pill`),
**Font** (`Segoe UI`, `Arial`, `Consolas`, `Georgia`), **Text size** (9–18 px),
**Weight** (bold on/off) and **Label position** (`Start`, `Center`, `End` along
the tab's long side). The two previews are drawn by the same routine as the real
tab, so a pill tab with Georgia 16 and a start-aligned label looks the same in the
editor and on the desktop.

![Edit window with both previews](docs/groups-edit.png)

Names are validated (empty, `.`/`..`, `\/:*?"<>|`, more than 64 characters and
existing folders are rejected, and the prompt or editor re-opens showing the
reason).

![New group prompt](docs/groups-prompt.png)

**Tray icon** — a dark tile with the three palette bars. Windows files new tray
icons in the overflow area, so click the `^` chevron to find it; you can drag it
onto the taskbar to keep it beside the clock.

| Item | Result |
|---|---|
| New group... | Same prompt as the tab menu; handy after deleting the last group |
| Show groups | Toggles the first group (same as `Ctrl+Alt+Space`) |
| Hide all panels | Closes whichever panel is open (`Ctrl+Alt+H`) |
| Start with Windows | Adds or removes the `Run` entry; the checkmark follows `autostart` |
| Exit | Removes the icon and quits |

![Tray menu](docs/groups-tray.png)

The icon is generated at startup — 32 px, 4× supersampled, with alpha — so the
build stays a single file. Swapping in a designed one later is a change inside
`src/icon.rs` and nothing else.

The desktop is not hijacked: the normal icons stay where they are, and tabs are
only visible while the desktop is showing. Press `Win+D` to get to them, exactly
like any other desktop content.

## Configuration

`%APPDATA%\Folders\config.json`, regenerated whenever something changes. If a
file named `folders.portable` sits next to the exe, the same file lives beside
the exe instead (see [Packaging](#packaging)).

```json
{
  "root": "C:\\Users\\me\\Groups",
  "default_edge": "right",
  "autostart": false,
  "groups": [
    { "folder": "Games", "edge": "right", "slot": 0, "anchor": null },
    { "folder": "Tools", "edge": "right", "slot": 1, "anchor": null, "cols": 8 },
    { "folder": "Work",  "edge": "right", "slot": 2,
      "anchor": { "x": 982, "y": 342 },
      "style": { "shape": "pill", "font": "Georgia", "size": 16,
                 "bold": false, "align": "start" } },
    { "folder": "3D",    "edge": "bottom", "slot": 3, "anchor": null,
      "opacity": 60, "color": "#5B8DEF" }
  ]
}
```

- `root` — folder whose subfolders are the groups.
- `default_edge` — `right` | `left` | `bottom` | `top`, used for new groups.
- `autostart` — write/remove the `Folders` value in
  `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` at startup; the tray menu
  toggles the same value.
- `groups[]` — `folder` name plus its position. `anchor: null` means docked to
  `edge` at `slot`; an `anchor` is a work-area-relative offset (top-left of the
  tab) and survives monitor or taskbar changes by being clamped back on screen.
  Two groups on the same edge of the same display with different slots stack
  along it; each display keeps its own stack. Deleting a group removes its entry
  here once its folder has been recycled.
- `monitor` — device name of the display the group lives on
  (`"\\\\.\\DISPLAY2"`), omitted for the primary. Dragging a tab to another
  display writes it; if that display is unplugged the group returns to the
  primary.
- `opacity` — opacity of the collapsed tab in percent (`30`–`100`, default `75`);
  omitted while the default applies.
- `color` — tab accent as `"#rrggbb"`; `null` (or omitted) uses the per-slot
  palette. The opened panel header uses the same colour.
- `cols` — icons per row in the opened panel (`1`–`12`, default `4`); omitted
  while the default applies. Dragging the panel's outer edge rewrites it, and it
  is also clamped to what the work area can show.
- `style` — tab look, omitted while everything is at its default:
  - `shape`: `square` | `rounded` (default, 10 px corner) | `pill` (half the
    short side);
  - `font`: any installed family. The editor offers `Segoe UI` (default),
    `Arial`, `Consolas` and `Georgia`; hand-edited names work too;
  - `size`: `9`–`18` px, default `13`;
  - `bold`: default `true`;
  - `align`: `start` | `center` (default) | `end` along the tab's long side.
    `start` is the top for vertical tabs and the leading edge for horizontal
    ones.

Values outside these ranges are clamped or replaced at load, so a hand-edited
file never leaves the app in an unpaintable state.

The files in a group are re-scanned when its folder changes on disk (mtime
check on hover) and at least once per process start. Hidden entries are
skipped; `.lnk` and `.url` extensions are trimmed like the desktop does.
Group **folders** are only discovered at startup for now.

## Packaging

The build is a **single portable exe** (`target\release\folders.exe`, ~450 KB,
static runtime, no installer). That is the recommended shape until the icon and
the final look are settled:

- **Portable now.** Copy the exe anywhere and run it. By default everything it
  writes goes to `%APPDATA%\Folders` (config, log). To keep the config next to the
  exe instead, create an empty file named `folders.portable` beside it: the whole
  folder can then move on a USB stick or be deleted without leaving anything
  behind. The autostart `Run` value is the only registry entry, and both the tray
  toggle and the config can remove it.
- **Installer later.** Once the icon and the final name are decided, the same exe
  can be wrapped in Inno Setup or an MSI — Start-menu shortcut, optional
  autostart, uninstall entry, stable install path — with no code changes. That is
  also the right moment for a code-signing certificate, because unsigned
  installers trip SmartScreen.

To hand a build to someone today: `cargo build --release`, then zip
`folders.exe` together with `README.md` and `LICENSE`.

**The recipient does not need Rust**, Cargo, Visual Studio or any installer - only
`folders.exe`. Do **not** send the `target\release` folder: it also holds
`deps\`, `build\`, `folders.pdb` and `.d` files, only the exe is needed. A zip with
`folders.exe`, `README.md` and `LICENSE` is the whole distribution.

The executable is linked against the C runtime **statically**
(`.cargo\config.toml` sets `+crt-static`), so it starts on a clean Windows 10/11
with no Visual C++ redistributable. Windows 10/11 ship the UCRT; there is nothing
else to install.

Building on your machine is only needed to produce a new exe after a code change;
it is not part of what end users do.

## Performance

Measured on Windows 10 22H2, four groups, the tray icon running and no panel
open:

| Metric | Value |
|---|---|
| Binary | ~450 KB (static CRT) |
| Working set | ~11 MB (~3 MB private) |
| Idle CPU over 10 s | 0.000 s |
| Threads / handles | 4 / ~184 |

There is no render loop, no polling of the mouse and no global hooks: paint
only happens on `WM_PAINT`, hover state comes from per-window `WM_MOUSEMOVE`.
The single timer is a 2 s watchdog that checks whether the desktop host moved.

## Limitations

- Windows must show the desktop (`Win+D`) for the tabs to be visible. That is
  the price of not being a topmost overlay.
- The icon menu is app-owned, not the shell's: it offers Open / Run as
  administrator / Open with / Show in Explorer / Properties but not entries
  installed by other programs (7-Zip, Git, antivirus...). Drag and drop is only
  desktop → tab; icons cannot be moved between groups or out of a group. Files
  on another drive are copied and then deleted, so a large folder takes as long
  as the copy.
- Windows files new tray icons in the overflow area; drag it onto the taskbar if
  you want it visible all the time.
- The editor offers four font families; any other installed family is only
  reachable by editing `config.json`.
- A folder created while the app is running appears after a restart.
- A panel never grows taller than the work area, so a group with many items and
  only one or two columns still clips at the bottom.
- Icons come from the shell's 256 px image list and are resampled to the grid
  cell. A few older icons only ship a 32 px bitmap, so they can look soft when
  drawn large.
- The tray icon is a placeholder drawn in code until a designed one replaces it.

## Roadmap

| Phase | Content |
|---|---|
| ✅ 0 | Prove that a window can live on the desktop (Win+D, explorer restart) |
| ✅ 1 | Groups from a root folder, per-group tabs and panels, icon grid, launch |
| ✅ 2 | Create/rename/reorder groups, free tab anchoring, autostart flag |
| ✅ 3 | Tab orientation on drag, group editor (name, opacity, colour), Commons Clause licence |
| ✅ 4 | Tab shape/font/size/alignment, generated tray icon with menu and autostart toggle, portable config |
| ✅ 5 | Desktop icon → tab drag and drop (OLE drop target), collision-safe moves |
| ✅ 6 | Resizable panel grid: drag a panel's outer edge, per-group `cols` |
| ✅ 7 | Delete a group: confirmation dialog, folder to the Recycle Bin, tabs rebuilt |
| ✅ 8 | Item menu (open, run as administrator, open with, reveal, properties) and the panel's folder button |
| 9 | Optional "hide desktop icons" mode with a guaranteed restore |
| ✅ 10 | Per-monitor work areas and DPI-scaled metrics: layout, fonts, icons, editor and dialogs follow each display's scale |
| 11 | Installer (Inno Setup or MSI) with a designed icon and code signing |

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
- Drop targets need `OleInitialize`, not just `CoInitializeEx`, plus the
  `implement` feature of the `windows` crate. `#[implement]` emits
  `::windows_core::` paths and the OLE trait must be implemented for the
  generated `<Type>_Impl`, so `windows-core` is a direct dependency.
- OLE reports `DragLeave` around the next `DragEnter`; clearing the highlight
  unconditionally would erase the tab the pointer just entered (see
  `App::clear_drop_hot`).
- `SHELLDLL_DefView` moves between `Progman` and a top-level `WorkerW` (Win+D,
  wallpaper changes), so the 2 s watchdog compares the current host with the one
  we attached to and rebuilds the windows when it differs.
- Popup menus and the text prompt run **nested message loops**, so they are
  opened outside every `App` borrow; otherwise the watchdog timer's `with()`
  would panic on a double `RefCell` borrow (`panic = "abort"`).
- A tab's orientation is a function of its position: docked tabs follow their
  edge, free tabs are horizontal unless `x` is within 48 px of the left/right
  work-area edge. Both `anchored_rect` and the painter use the same rule, so a
  drop, a restart and a DPI/work-area change always agree and nothing has to be
  remembered or polled.
- `edit::ask` is a popup built from GDI plus one `EDIT` control; the two sliders,
  the colour swatches, the chips and the previews are hit-tested and drawn by
  hand. It returns the values (or `None` on cancel) and re-opens with the error
  note when the name is rejected. Both previews call `tab::paint_face`, the same
  routine the real tabs use, so the editor cannot drift from the desktop.
- Tab shapes are `SetWindowRgn` regions, not painted corners: the desktop shows
  through the cut corners and the click area matches the silhouette. The window
  owns the region after the call, so `restyle` creates a fresh one and lets
  Windows delete the old one; a square tab uses `CreateRectRgn`, rounded and pill
  use `CreateRoundRectRgn` with a doubled radius.
- The tray icon is generated at startup (32 px, 4× supersampled, straight-alpha
  32 bpp DIB handed to `CreateIconIndirect`), so there is no resource file to keep
  in sync; replacing it means returning a different `HICON` from `icon.rs`.
  `NIM_ADD` is repeated when `TaskbarCreated` arrives, because an Explorer restart
  takes the icon with it.
- The tray icon owns a separate hidden `FoldersTray` popup window. Its menu runs a
  nested message loop, so the `App` borrow is taken before and after the menu,
  never across it — same rule as tab menus and `edit::ask`.
- `TrackPopupMenu` takes focus away from the desktop, so the previous foreground
  window is restored afterwards or the tabs would stop receiving hover.
- Delete a group's tab with `DestroyWindow` only after clearing `open`/`hover`;
  hidden `WS_CHILD` windows do not own their z-order until shown, so panels are
  shown first and placed with `SetWindowPos` afterwards.
- Panel resizing is arithmetic on two numbers: which edge is free (`grip_edges`
  compares the panel's centre with the tab's, so docked and free panels use the
  same rule) and the cursor's distance from that edge. The grid snaps to whole
  cells, the panel is re-placed from the pinned edge on every `WM_MOUSEMOVE`, and
  the column count is saved on `WM_LBUTTONUP`. `WM_CAPTURECHANGED` rolls the
  count back, so losing capture never leaves a half-applied size behind.
- The hide timer is disarmed and skipped while a resize owns the capture, and
  `maybe_hide` accepts an 8 px border around the panel: a release lands exactly
  on the outer edge (the width snaps under the cursor), and without the margin
  the panel would disappear the moment the button comes up.
- Group deletion is `SHFileOperationW(FO_DELETE)` with `FOF_ALLOWUNDO` and the
  shell's own UI off (`FOF_SILENT | FOF_NOCONFIRMATION | FOF_NOERRORUI`), so the
  folder and its contents land in the Recycle Bin and our dialog reports any
  error. `SHFILEOPSTRUCTW.fFlags` is a 16-bit field even though the constants are
  32-bit, and `pFrom` is a double-null-terminated list because the same call can
  take several paths.
- `prompt::confirm` is the text prompt's window with a second layout: body text
  instead of the `EDIT`, a red action button, and Enter treated as Cancel so only
  a click on *Delete* can confirm. `prompt::alert` is the same popup with a single
  button.
- Every tab and panel stores its group index in `GWLP_USERDATA`, and every drop
  target stores one too, so deleting a group destroys and recreates all remaining
  tabs (`App::rebuild`) instead of renumbering anything. `respawn` reuses it after
  an Explorer restart.
- The item menu is deliberately **not** `IContextMenu`: it is four
  `ShellExecuteEx` calls (default verb, `runas`, `properties` with
  `SEE_MASK_INVOKEIDLIST`), `SHOpenWithDialog` for "Open with" and
  `explorer.exe /select,` for "Show in Explorer". No COM and no third-party
  extensions, at the cost of not showing 7-Zip/Git entries. A cancelled UAC
  prompt (`ERROR_CANCELLED`) is treated as success, not an error. The menu runs
  outside the `App` borrow, like the tab menu, and the panel is hidden only after
  an entry has been chosen.
- The header's folder button reuses the resize grip's pattern: `App::folder_hot`
  is set from the panel's `WM_MOUSEMOVE`, cleared when the panel hides, and
  `WM_SETCURSOR` returns `IDC_HAND` over it. The arrow is two filled polygons
  (shaft and head) in a 24 px design space, drawn at 75 % per paint with
  `Polygon`, so there is no bitmap or resource to keep in sync.
- Layout is monitor-relative, not screen-relative. `config::monitors()` enumerates
  the displays once and caches `GetMonitorInfoW.rcWork` per device (the usable
  rectangle, so a secondary taskbar is respected), refreshing on
  `WM_DISPLAYCHANGE`, `WM_DPICHANGED` and on
  `WM_SETTINGCHANGE(SPI_SETWORKAREA)`. A group stores the device it lives on
  (`None` = primary), slots are unique per display and edge, and a dropped tab
  takes its anchor relative to the display it landed on (`monitor_for_rect`).
  Panels are sized and clamped inside that display, so a docked tab on a
  1366-wide screen does not open a panel off its edge. When a display
  disappears its groups fall back to the primary and duplicate slots are
  reassigned (`App::settle_monitors`).
- Density is part of the work area: `config::Area` is an `rcWork` plus a
  `config::Scale`, and every geometry function takes one. The constants stay
  written in 96-dpi pixels (`TAB_THICK`, `CELL_W`, `PANEL_HEADER`...), so layout
  math is unchanged while `Scale::px` multiplies at the edge. A free tab's
  `anchor` is stored in those same units (`Scale::unpx` when dropped,
  `Scale::px` when painted), so it survives a scaling change; `cols` is a count
  and needs no conversion. Painter code receives `Group::scale()` and scales
  fonts, cells, radii and the arrow with it; icons come from `SHIL_JUMBO`
  (256 px, `SHIL_EXTRALARGE` fallback) and are shrunk by `DrawIconEx` to the
  physical cell, so they are not blurry at 150 %.
- The editor and the prompt dialogs lay themselves out in a fixed 96-dpi space
  and paint through an `MM_ANISOTROPIC` mapping (`SetWindowExtEx` = design size,
  `SetViewportExtEx` = client pixels). That scales every shape and GDI font
  without touching each constant, and hit tests divide the cursor position by the
  same factor (`cursor_pos`, `to_logical`). The `EDIT` control is a real child
  window, so its rect and font are scaled explicitly.
- Text is still GDI, deliberately. DirectWrite would need an
  `IDWriteTextRenderer` and a text layout per label to keep word wrapping and
  ellipsis, and Direct2D render targets would fight the `SetWindowRgn` shapes
  these windows use; for 9–18 px labels at ClearType quality the visual gain does
  not pay for the size and per-paint cost. DPI scaling was the real problem, and
  it is solved with scaled metrics instead.

## License

MIT with the [Commons Clause](https://commonsclause.com) condition — see
[LICENSE](LICENSE). © 2026 Geanfranco Biagi.

You can use, modify and redistribute the software, including inside a company,
but you may not **sell** it or offer a product or paid service whose value comes
mainly from it (hosting, support contracts, repackaging). This is a
*source-available* licence, not an OSI-approved open-source one.
