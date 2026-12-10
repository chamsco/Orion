# Orion

Taskbar replacement for Windows 11: a centred cluster of islands at the top of each monitor (memory, date/time/battery, a Dynamic-Island style pill, Start + apps), optional taskbar hiding with crash recovery. Rust + Slint. The look follows Oriel's layout closely at Charles's request; no Oriel code or assets are used.

Status: **v4. Built on Linux and cross-compiled for Windows; each build is tried by hand on Windows, no automated Windows tests.**

## Crates
| crate | job |
|---|---|
| `orion-core` | config (TOML), island layout maths, pill priority. No OS code, tests run anywhere |
| `orion-platform` | all Win32/WinRT: overlay window styles + click-through region, AppBar, taskbar hide/restore + crash marker, open windows + icons, media (SMTC), game-mode signals, wallpaper accent |
| `orion-guard` | watchdog: starts `orion.exe`, restores the taskbar after *any* exit, restarts on crash, gives up after 3 crashes/min |
| `orion` (`orion-app`) | Slint UI (`ui/bar.slint`) wired to the above |

## Run
Start `orion.exe` or `orion-guard.exe`; `orion.exe` hands itself over to the guard, so the Windows taskbar always comes back if Orion dies. Only one copy runs at a time.

- **Taskbar:** Orion replaces it while it runs. The taskbar is set to auto-hide, given an empty window region, and re-hidden the instant Explorer shows it (WinEvent hook on Explorer). Right-click the pill → *Show Windows taskbar* to get it back; the setting is saved. Tray icons are not reachable while it is hidden (no tray island yet). Win+A (quick settings) and Win+N (notifications) still work.
- **Pill:** hover for a peek (now playing, a new notification, the timer, or the date and weather); click to open the panel. The panel closes 0.7 s after the pointer leaves, on a click elsewhere, or by clicking its header.
- **Panel:** greeting with your first name, date, weather, time; focus session; the last notifications; now playing with controls; timer and focus tiles.
- **Apps island:** shows the apps pinned to your Windows taskbar (until you pin/unpin from Orion's menu, which makes the list Orion's own), then open apps. A dot marks apps with windows. Rest on an app with windows to see them in a peek with live previews; click a card to switch, × or middle-click to close it. Clicking an app with one window switches to it (or minimises it if it is already in front); with several, the click opens the peek.
- **Quick settings:** click the date/time island; it opens to the left. Wi-Fi and Bluetooth tiles (click to switch, arrow for settings), volume slider (click the speaker to mute), mic mute, Snip, Night light and Output (open their settings pages; Windows has no public switch for them), Lock, do not disturb (moon), Windows settings (gear).
- **Start:** the Windows logo opens Orion's Start: type to search apps (↑/↓ and Enter, Esc to clear or close), pinned apps (your taskbar pins), All apps, recent files, and lock/sleep/restart/shut down (restart and shut down need a second click within 3 s). Right-click the logo for the Windows Start menu, or untick *Use Orion's Start*. The Win key still opens the Windows Start menu (no keyboard hook, by design).
- **Right-click** any island, the Start button or an app for its menu (settings, do not disturb, hide for 8 s, show/hide taskbar, quit; Task Manager; date/time and weather town; pin/unpin, new window, close).
- **Weather:** right-click the date island → *Set weather town…*, type the town after `town =` in `[weather]`, save. Orion reloads the file by itself. Data from Open-Meteo (only the town name and its coordinates are sent).
- **Notifications:** Windows asks once whether Orion may read notifications. If refused, the panel shows a card that opens the setting.
- **Waveform:** moves only while sound actually comes out of the speakers (default output's peak meter); still otherwise.
- **Colours:** islands are a dark version of the wallpaper's main colour (the hue covering the most area), and fade when the wallpaper changes.
- Panic button: `orion-guard.exe --restore` (or `orion.exe --restore`) puts the taskbar back.
- Config: `%APPDATA%\Orion\config.toml` (created on first run; edits apply live). Logs: `%LOCALAPPDATA%\Orion\logs\`.
- Renderer: default is femtovg (OpenGL). If the bar has a black background instead of being transparent, try `set SLINT_BACKEND=winit-software` before starting.

## Game mode
Overlay hides when Windows reports a fullscreen app/presentation, or when the foreground exe is in `[game_mode] exe_names`. It leaves after three clear seconds. Nothing is hooked or injected for input; the only hook is the WinEvent one on Explorer's process.

## Previewing the UI without Windows
`tools/preview` renders the Slint UI to PNG frames with the software renderer (any OS):
`cd tools/preview && cargo run --release -- <background.png> <out-dir>`

## Not built yet
Memory/task-manager panel, tray icons ("Background" row), account picture, file search in Start, wallpaper widget, Win-key launcher and Alt+Tab (M2), calendar/stash/to-do (M3), AI chat, settings UI, installer.
