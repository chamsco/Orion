# Orion

Taskbar replacement for Windows 11: three islands (apps, pill, status) in a transparent overlay, a Dynamic-Island style pill with now-playing, optional taskbar hiding with crash recovery. Rust + Slint. Own design; Oriel is a behavioural reference only.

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

- Quit: right-click the clock island, then left-click "Quit Orion".
- Panic button: `orion-guard.exe --restore` (or `orion.exe --restore`) puts the taskbar back.
- Config: `%APPDATA%\Orion\config.toml` (created on first run). Taskbar hiding is **off** by default: set `[shell] hide_taskbar = true`.
- Logs: `%LOCALAPPDATA%\Orion\logs\`.
- Renderer: default is femtovg (OpenGL). If the bar has a black background instead of being transparent, try `set SLINT_BACKEND=winit-software` before starting.

## Game mode
Overlay hides when Windows reports a fullscreen app/presentation, or when the foreground exe is in `[game_mode] exe_names`. It leaves after two clear seconds. No keyboard hook exists yet (M2); when it does it must be removed in game mode.

## Not built yet
Win-key launcher and Alt+Tab (M2), notifications/timers/calendar/weather (M3), widgets (M4), AI chat, settings UI, installer.
