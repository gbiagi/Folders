# Folders

Desktop groups for Windows. Your shortcuts stop covering the wallpaper: each
group becomes a tab attached to a screen edge (or placed anywhere you like), and
the group's panel only appears while you are using it.

![Three tabs on the right edge, Tools panel open](docs/groups-desktop.png)

Status: **phase 3** — groups, tabs, panels, icons and launching work; tabs can be
created, edited (name, colour, opacity), reordered and dragged anywhere on screen.
Drag & drop, the tray icon and the shell context menu are still ahead.

## How it works

- **Groups are real folders.** Every subfolder of the groups root becomes a
  group; the panel lists what is inside. Nothing is hidden inside the app, so
  uninstalling loses nothing and you can manage the same folders in Explorer.
- The root defaults to `%USERPROFILE%\Groups` and is created on first run. It is
  deliberately outside `%USERPROFILE%\Desktop` so the groups never show up as
  desktop icons.
- Every group gets a **tab** (`116 × 38 px`). Vertical tabs on the left and right
  edges are `38 × 116 px`; top and bottom tabs stay horizontal. Several groups on
  the same edge stack along it in `slot` order; a tab can also be dragged
  anywhere on the screen and stays exactly there (`anchor` in the config).
- A free tab is **horizontal by default**. Dropped against the left or right
  work-area edge it snaps flush and stands **vertical**; dragged away from the
  edge it turns horizontal again. The orientation is derived from the stored
  anchor when the tab is painted, so nothing is polled or tracked.
- Tabs can be recoloured and their collapsed opacity adjusted per group from the
  **Edit** window.
- Hovering a tab opens that group's **panel** next to it; leaving the tab and
  the panel hides it again after 300 ms. Only one panel is open at a time. A
  free tab opens its panel towards whichever side has more room.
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
| Drag a tab | Moves the group to a free position; the left/right edge makes it vertical |
| Right-click a tab | Group menu (see below) |
| `Ctrl+Alt+Space` | Toggle the first group |
| `Ctrl+Alt+H` | Hide all panels |
| `Ctrl+Alt+Q` | Quit (no tray icon yet) |

**Tab menu** (right-click a tab):

| Item | Result |
|---|---|
| New group... | Prompts for a name, creates the folder and a tab for it |
| Edit... | Opens the editor: rename, collapsed opacity, tab colour |
| Move up / Move down | Swaps the tab with its neighbour on the same edge |
| Dock right / left / top / bottom | Puts the tab back on an edge, in slot order |

![Tab menu over the Work panel](docs/groups-menu.png)

**Edit window** — the name is validated like the new-group prompt (and re-opens
with the reason if it is rejected), the slider sets the opacity of the collapsed
tab (30–100 %), and the swatches pick the tab colour. *Automatic* keeps the
colour the slot palette assigns, and the preview chip always shows the current
result.

![Edit window](docs/groups-edit.png)

Names are validated (empty, `.`/`..`, `\/:*?"<>|`, more than 64 characters and
existing folders are rejected, and the prompt or editor re-opens showing the
reason).

![New group prompt](docs/groups-prompt.png)

The desktop is not hijacked: the normal icons stay where they are, and tabs are
only visible while the desktop is showing. Press `Win+D` to get to them, exactly
like any other desktop content.

## Configuration

`%APPDATA%\Folders\config.json`, regenerated whenever something changes:

```json
{
  "root": "C:\\Users\\me\\Groups",
  "default_edge": "right",
  "autostart": false,
  "groups": [
    { "folder": "Games", "edge": "right", "slot": 0, "anchor": null },
    { "folder": "Tools", "edge": "right", "slot": 1, "anchor": null },
    { "folder": "Work",  "edge": "right", "slot": 2,
      "anchor": { "x": 982, "y": 342 } },
    { "folder": "3D",    "edge": "bottom", "slot": 3, "anchor": null,
      "opacity": 60, "color": "#5B8DEF" }
  ]
}
```

- `root` — folder whose subfolders are the groups.
- `default_edge` — `right` | `left` | `bottom` | `top`, used for new groups.
- `autostart` — write/remove the `Folders` value in
  `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` at startup. A tray toggle
  will expose the same switch later.
- `groups[]` — `folder` name plus its position. `anchor: null` means docked to
  `edge` at `slot`; an `anchor` is a work-area-relative offset (top-left of the
  tab) and survives monitor or taskbar changes by being clamped back on screen.
  Two groups on the same edge with different slots stack along it.
- `opacity` — opacity of the collapsed tab in percent (`30`–`100`, default `75`);
  omitted while the default applies.
- `color` — tab accent as `"#rrggbb"`; `null` (or omitted) uses the per-slot
  palette. The opened panel header uses the same colour.

The files in a group are re-scanned when its folder changes on disk (mtime
check on hover) and at least once per process start. Hidden entries are
skipped; `.lnk` and `.url` extensions are trimmed like the desktop does.
Group **folders** are only discovered at startup for now.

## Performance

Measured on Windows 10 22H2, three groups:

| Metric | Value |
|---|---|
| Binary | ~286 KB |
| Working set | ~17 MB (~6 MB private) |
| Idle CPU over 10 s | 0.000 s |
| Threads / handles | 6 / ~311 |

There is no render loop, no polling of the mouse and no global hooks: paint
only happens on `WM_PAINT`, hover state comes from per-window `WM_MOUSEMOVE`.
The single timer is a 2 s watchdog that checks whether the desktop host moved.

## Limitations

- Windows must show the desktop (`Win+D`) for the tabs to be visible. That is
  the price of not being a topmost overlay.
- Layout uses the primary monitor work area; a tab dragged to another monitor
  snaps back to the primary. Per-monitor anchors are on the roadmap.
- No drag & drop of files into groups, no shell context menu and no tray icon
  yet; autostart is only configurable in `config.json` for now.
- A folder created while the app is running appears after a restart.
- Icons come from the shell image list at 48 px (32 px fallback); per-monitor
  DPI scaling for the panel is basic.

## Roadmap

| Phase | Content |
|---|---|
| ✅ 0 | Prove that a window can live on the desktop (Win+D, explorer restart) |
| ✅ 1 | Groups from a root folder, per-group tabs and panels, icon grid, launch |
| ✅ 2 | Create/rename/reorder groups, free tab anchoring, autostart flag |
| ✅ 3 | Tab orientation on drag, group editor (name, opacity, colour), Commons Clause licence |
| 4 | Drag & drop between groups, shell context menu, tray icon with autostart toggle |
| 5 | Optional "hide desktop icons" mode with a guaranteed restore |
| 6 | Per-monitor work areas; Direct2D icons and DPI-crisp rendering |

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
- Popup menus and the text prompt run **nested message loops**, so they are
  opened outside every `App` borrow; otherwise the watchdog timer's `with()`
  would panic on a double `RefCell` borrow (`panic = "abort"`).
- A tab's orientation is a function of its position: docked tabs follow their
  edge, free tabs are horizontal unless `x` is within 48 px of the left/right
  work-area edge. Both `anchored_rect` and the painter use the same rule, so a
  drop, a restart and a DPI/work-area change always agree and nothing has to be
  remembered or polled.
- `edit::ask` is a popup built from GDI plus one `EDIT` control; the slider and
  swatches are hit-tested by hand. It returns the values (or `None` on cancel)
  and re-opens with the error note when the name is rejected.
- `TrackPopupMenu` takes focus away from the desktop, so the previous foreground
  window is restored afterwards or the tabs would stop receiving hover.
- Delete a group's tab with `DestroyWindow` only after clearing `open`/`hover`;
  hidden `WS_CHILD` windows do not own their z-order until shown, so panels are
  shown first and placed with `SetWindowPos` afterwards.

## License

MIT with the [Commons Clause](https://commonsclause.com) condition — see
[LICENSE](LICENSE). © 2026 Geanfranco Biagi.

You can use, modify and redistribute the software, including inside a company,
but you may not **sell** it or offer a product or paid service whose value comes
mainly from it (hosting, support contracts, repackaging). This is a
*source-available* licence, not an OSI-approved open-source one.
