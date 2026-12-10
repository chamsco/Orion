# Orion

Taskbar replacement for Windows 11: a centred cluster of islands at the top of each monitor (memory, date/time/battery, a Dynamic-Island style pill, Start + apps), optional taskbar hiding with crash recovery. Rust + Slint. The look follows Oriel's layout closely at Charles's request; no Oriel code or assets are used.

Status: **M0 spike + M1 MVP, untested on real Windows.** Built on Linux, cross-checked for Windows.

## Crates
| crate | job |
|---|---|
| `orion-core` | config (TOML), island layout maths, pill priority. No OS code, tests run anywhere |
| `orion-platform` | all Win32/WinRT: overlay window styles + click-through region, AppBar, taskbar hide/restore + crash marker, open windows + icons, media (SMTC), game-mode signals, wallpaper accent |
| `orion-guard` | watchdog: starts `orion.exe`, restores the taskbar after *any* exit, restarts on crash, gives up after 3 crashes/min |
| `orion` (`orion-app`) | Slint UI (`ui/bar.slint`) wired to the above |

## Run
Start **`orion-guard.exe`** (it launches `orion.exe` from the same folder). Starting `orion.exe` directly works too but has no crash restart.

- Pill: click it to open the panel (greeting, time, media controls); it closes when the pointer has been away for 0.7 s, or click its header.
- Quit: right-click the pill, then left-click it within 4 s.
- Start: the Windows logo at the left of the apps island opens the Start menu.
- Panic button: `orion-guard.exe --restore` (or `orion.exe --restore`) puts the taskbar back.
- Config: `%APPDATA%\Orion\config.toml` (created on first run). Taskbar hiding is **off** by default: set `[shell] hide_taskbar = true`.
- Logs: `%LOCALAPPDATA%\Orion\logs\`.
- Renderer: default is femtovg (OpenGL). If the bar has a black background instead of being transparent, try `set SLINT_BACKEND=winit-software` before starting.

## Game mode
Overlay hides when Windows reports a fullscreen app/presentation, or when the foreground exe is in `[game_mode] exe_names`. It leaves after two clear seconds. No keyboard hook exists yet (M2); when it does it must be removed in game mode.

## Previewing the UI without Windows
`tools/preview` renders the Slint UI to PNG frames with the software renderer (any OS):
`cd tools/preview && cargo run --release -- <background.png> <out-dir>`

## Not built yet
Weather and Wi-Fi in the status island, wallpaper widget, Win-key launcher and Alt+Tab (M2), notifications/timers/calendar/weather (M3), widgets (M4), AI chat, settings UI, installer.
