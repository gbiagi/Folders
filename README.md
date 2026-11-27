# Folders

> **Desktop groups for Windows.** Every folder becomes a tab that stays out of
> the way until you need it — no icons covering the wallpaper, no extra window in
> the taskbar.

![Windows 10 | 11](https://img.shields.io/badge/platform-Windows%2010%20%7C%2011-0078D4?logo=windows&logoColor=white)
![Built with Rust](https://img.shields.io/badge/built%20with-Rust-000000?logo=rust&logoColor=white)
![Single exe](https://img.shields.io/badge/single%20exe-~480%20KB-3FB950)
![Licence](https://img.shields.io/badge/licence-source--available-F0B429)

![Tabs on the desktop, with one panel open](docs/desktop.jpg)

Folders turns each subfolder of a root directory into a **tab** on the desktop.
Hover a tab and the group's icons appear next to it; move away and they are gone.
The groups are ordinary folders on disk, so nothing is trapped inside the app.
It ships as one portable exe — no installer, no runtime, no background services.

---

## ✨ What it does

- **Tabs instead of desktop icons.** Tabs sit on a screen edge (or anywhere you
  drag them) and open their panel on hover. They live in the desktop window tree,
  so they show up with `Win+D` and never float over games or full-screen video.
- **Real folders.** Every group is a directory under `%USERPROFILE%\Groups` by
  default. Rename or move things in Explorer and the panel follows on next hover.
- **Per-display layout.** Each screen keeps its own dock stacks, free positions
  and panels, respecting its taskbar. Layout is re-read on `WM_DISPLAYCHANGE`,
  `WM_DPICHANGED` and taskbar moves — nothing is polled.
- **Follows the display's scaling.** Sizes are authored at 96 dpi and multiplied
  by each screen's effective DPI, so tabs, fonts, cells and the folder arrow stay
  the same physical size at 100 %, 150 % or 200 %. Icons come from the shell's
  256 px image list and are drawn at the cell size.
- **Resizable grid.** Drag a panel's outer edge to widen or narrow it, 1–12
  columns, remembered per group.
- **Desktop → tab drag & drop.** Drop a file on a tab and it moves into that
  group's folder, with Explorer's `name (2).ext` collision rule.
- **Small file menu.** Right-click an icon for Open, Run as administrator, Open
  with…, Show in Explorer and Properties.
- **Tray icon and autostart.** The tray carries New group, Show groups, Hide all,
  Start with Windows and Exit.

---

## 🖱️ Everyday use

| Action | Result |
|---|---|
| Hover a tab | Opens the group's panel |
| Move away | Panel hides after ~300 ms |
| Click a tab | Toggles the panel |
| Click an icon | Launches it |
| Right-click an icon | Open, Run as administrator, Open with…, Show in Explorer, Properties |
| Click the arrow in a panel header | Opens the group's folder in Explorer |
| Drag a panel's outer edge | Changes the icon grid (1–12 columns) |
| Drag a desktop icon onto a tab | Moves the file into that group |
| Drag a tab | Moves it; near the left/right edge it turns vertical |
| Right-click a tab | New group, Edit, Move up/down, Dock, Delete |
| `Ctrl+Alt+Space` / `Ctrl+Alt+H` / `Ctrl+Alt+Q` | First group / hide all / quit |

![An open panel](docs/panel.png)

**Tab menu** — new group, editor, reorder, dock to an edge, or delete the group
(after a confirmation; its folder goes to the Recycle Bin).

![Tab menu](docs/menu.png)

---

## 🎨 Make it yours

The editor changes the name, the collapsed tab's opacity (30–100 %), the accent
colour and the tab itself: square, rounded or pill corners, four font families
(any installed family works from `config.json`), 9–18 px text, bold or regular,
and the label pinned to the start, centre or end. Both previews use the same
painting code as the real tab, so they cannot drift.

![Edit group](docs/editor.png)

---

## ⚙️ Configuration

`%APPDATA%\Folders\config.json` is rewritten whenever something changes. Put an
empty `folders.portable` next to the exe and the same file lives beside it.

```json
{
  "root": "C:\\Users\\me\\Groups",
  "default_edge": "right",
  "autostart": false,
  "groups": [
    { "folder": "Games", "edge": "right", "slot": 0, "anchor": null },
    { "folder": "Work",  "edge": "right", "slot": 1,
      "anchor": { "x": 982, "y": 342 }, "cols": 6,
      "style": { "shape": "pill", "font": "Georgia", "size": 16,
                 "bold": false, "align": "start" } }
  ]
}
```

<details>
<summary><b>Every key</b></summary>

- `root` — folder whose subfolders are the groups.
- `default_edge` — `right` | `left` | `top` | `bottom` for new groups.
- `autostart` — mirrors the `Run` registry entry; the tray toggles the same value.
- `groups[].folder` — folder name inside `root`.
- `groups[].edge` / `slot` — dock edge and order along it.
- `groups[].anchor` — free position, a 96-dpi offset from the work-area corner;
  `null` means docked.
- `groups[].monitor` — display device name (`"\\\\.\\DISPLAY2"`), omitted for the
  primary.
- `groups[].opacity` — 30–100, default 75.
- `groups[].color` — `"#rrggbb"`, or omitted for the per-slot palette.
- `groups[].cols` — icons per row, 1–12, default 4.
- `groups[].style.shape` — `square` | `rounded` | `pill`.
- `groups[].style.font` — any installed family.
- `groups[].style.size` — 9–18, default 13.
- `groups[].style.bold` — default `true`.
- `groups[].style.align` — `start` | `center` | `end`.

Values outside these ranges are clamped at load, so a hand-edited file never
leaves the app in an unpaintable state.

</details>

---

## 📦 Getting it

The release build is **one portable exe** (`target\release\folders.exe`, ~480 KB,
static C runtime). Copy it anywhere and run it: no Rust, no Visual Studio, no
redistributable, no installer. Windows 10 or 11.

- Config and log go to `%APPDATA%\Folders`. Create an empty `folders.portable`
  beside the exe to keep them next to it instead.
- **Start with Windows** adds one `Run` entry; the tray menu or the config can
  remove it.
- Idle cost is one 2 s desktop-host watchdog: no render loop, no mouse polling and
  no global hooks. Working set is ~13 MB.

Build it yourself with `cargo build --release` (or
`& "$env:USERPROFILE\.cargo\bin\cargo.exe" run --release`). Set `FOLDERS_LOG=1`
to append diagnostics to `folders.log`; only one instance runs.

---

## 🧱 How it works

<details>
<summary><b>Development notes</b></summary>

- Tabs and panels are `WS_POPUP` windows reparented under `Progman` (or the
  `WorkerW` that hosts `SHELLDLL_DefView`) and switched to `WS_CHILD`; creating
  them as children directly fails with `ERROR_MOD_NOT_FOUND`.
- A 2 s watchdog compares the current desktop host with the attached one and
  rebuilds the windows after an Explorer restart or a wallpaper change.
- Tab shapes are `SetWindowRgn` regions, so the desktop shows through the cut
  corners and the click area matches the silhouette.
- Layout is `config::Area` = work-area `RECT` + `config::Scale`; geometry
  functions take one, and `Scale::px` multiplies the 96-dpi constants at the edge.
  Anchors are stored in the same 96-dpi units, so they survive a scaling change.
- The editor and prompt dialogs paint in a fixed 96-dpi space through an
  `MM_ANISOTROPIC` mapping, with hit tests converting the cursor back.
- Text is GDI on purpose: DirectWrite would need a text renderer and a layout per
  label, and Direct2D targets fight the window regions, for no visible gain at
  9–18 px.
- Tabs are OLE drop targets (`OleInitialize`, `#[implement]`), so drops cost
  nothing when idle. OLE reports `DragLeave` around the next `DragEnter`, which
  the highlight code accounts for.
- Menus and prompts run nested message loops, so they are always opened outside
  the `App` borrow.
- Icons come from `SHIL_JUMBO` (256 px, 48 px fallback); the shell pads some
  legacy icons into a corner of the jumbo canvas, and those are detected and
  replaced by the 48 px entry.

</details>

---

## ⚠️ Limits

- The desktop must be showing (`Win+D`) for the tabs to be visible.
- The icon menu is app-owned: entries installed by other programs (7-Zip, Git,
  antivirus…) are not listed.
- Drag and drop is desktop → tab only; icons cannot be moved between groups.
- A folder created while the app is running appears after a restart.
- A panel never grows taller than the work area, and very long names can clip
  their third line.
- Windows files new tray icons in the overflow area; drag it onto the taskbar to
  keep it visible.

---

## 📄 Licence

MIT with the [Commons Clause](https://commonsclause.com) — see [LICENSE](LICENSE).
© 2026 Geanfranco Biagi.

You may use, modify and redistribute it, including inside a company, but you may
not **sell** it or offer a paid product or service whose value comes mainly from
it. This is *source-available*, not OSI-approved open source.
