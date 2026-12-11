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
- **Pill:** grows a little under the pointer; hover for a peek (now playing, a new notification, the timer, or the date and weather); click to open the panel. The panel closes 0.7 s after the pointer leaves, on a click elsewhere, or by clicking its header. During focus the pill shows *Focus · until HH:MM* and no notifications. A ring around the pill empties as the timer or focus session runs out; it turns red in the last 10 % and blinks when the timer ends.
- **Home panel (tiles, the default since 0.8):** greeting, date, weather chip and clock; the latest three notifications; now playing with synced lyrics (LRCLIB; only title, artist and length are sent); Timer, Focus, Stash, AI chat, To-do and Notifications tiles that open their own view; a Today card with the week and a box to add things. The weather chip opens the weather: now, the next hours, wind, humidity, UV, rain, visibility, pressure, cloud, sun, and seven days (Open-Meteo).
- **Home panel, list layout** (Settings → Home panel): name, date, weather and clock; now playing; timer and focus; Stash; to-do; notifications; calendar. *Settings → Home panel* switches to *Tiles* (compact tiles, each opens its section) and hides sections you do not use.
- **Memory island:** rest on it for a peek (use in %, GB of GB); click for the full card with the apps using the most memory and a Task Manager button. The app list is read only while the card is open; games and anti-cheat programs (Vanguard, EAC, BattlEye, your game list) are never opened.
- **Background (tray icons):** the apps' tray icons, in the memory card. Click, double-click and right-click as on the Windows taskbar; the name shows on hover. Orion hosts the tray itself (a hidden `Shell_TrayWnd` window above Explorer's) and passes every message on to Explorer, so Explorer's tray stays complete. When Orion closes or crashes, apps are told to put their icons back (TaskbarCreated). Turn it off in Settings → Islands.
- **Calendar events:** paste secret iCal addresses in Settings → Home panel → Calendars (Google: calendar settings → *Secret address in iCal format*; Outlook: *Publish* → ICS). Days with events get a dot; *Up next* lists the next 7 days; the tiles layout shows the next event. Refreshed every 15 minutes. Repeats: daily, weekly (with days), monthly, yearly, with exceptions. Time zones other than yours are read as your local time.
- **One-time codes:** a notification with a sign-in code puts the code in the Stash (*Codes*) and in the pill. Worked out on this PC.
- **Stash view:** All / Text / Files / Codes, with sizes; click to copy or open.
- **Stash alerts:** a new screenshot or finished download shows in the pill for a few seconds (Settings → Notifications).
- **Stash:** copied text, images and files, new screenshots (Pictures\Screenshots) and finished downloads go in by itself (last 30). Click an item to copy it again (files open), × to remove, *Clear* to empty it. Content that apps mark as private (password managers) is skipped. Kept in `%LOCALAPPDATA%\Orion\stash\`.
- **Notifications:** click one to open its app; swipe it sideways (past about a third of its width) or press × to dismiss it from Windows too; the bookmark keeps it in the Stash.
- **AI chat (0.9):** the AI tile in the home panel (or Settings → AI chat → *Open chat*) opens a chat card under the pill. Claude (Anthropic Messages API, `claude-opus-5-5` by default, with the server-side refusal fallback) or ChatGPT (OpenAI Chat Completions, model name in settings), with your own key. Enter sends; *+* starts a new chat. The chat is kept in `%LOCALAPPDATA%\Orion\chat.json`; keys stay sealed in `keys.bin`.
- **Weather town:** leave *Town* empty to have it guessed from your internet address (GeoJS, once per start); type `off` to hide the weather.
- **Lyrics in the closed pill:** while a song with synced lyrics plays, the pill shows the line being sung; each new line slides up.
- **To-do:** type in *Add a task*, Enter to add; click the circle to tick it. Saved in `todo.json`.
- **Apps island:** shows the apps pinned to your Windows taskbar (until you pin/unpin from Orion's menu, which makes the list Orion's own), then open apps. A dot marks apps with windows. Rest on an app with windows to see them in a peek with live previews; rest on a card to bring that window to the front for a look (minimised ones too; it goes back when you leave); click a card to switch, × or middle-click to close it. Clicking an app with one window switches to it (or minimises it if it is already in front); with several, the click opens the peek.
- **Date/time peek:** rest on the date/time island for Wi-Fi, Bluetooth, mic, snip and lock buttons and a volume bar (drag or click).
- **Quick settings:** click the date/time island; it opens to the left. Wi-Fi and Bluetooth tiles (click to switch, arrow for settings), volume slider (click the speaker to mute), mic mute, Snip, Night light and Output (open their settings pages; Windows has no public switch for them), Lock, do not disturb (moon), settings (gear: opens Orion's settings). The account picture is your Windows one.
- **Start-up:** the pill falls in as a drop and says *Orion*, then each island buds off it as a drop, still tied to it by a liquid neck that thins and snaps, then grows into its full width (Settings → Appearance turns it off).
- **Joins:** peeks, right-click menus, settings and Alt+Tab hang 6 px under their island, tied to it by a short liquid bridge with a concave notch at each end, and to every other island they sit under. Full cards (memory, wallpaper picker) pinch off and float just below.
- **Alt+Tab:** Orion's switcher hangs from the pill: every window with a live preview, numbered. Tab / Shift+Tab or the arrows move, 1-9 jumps, Del closes the selected window, Esc cancels, letting go of Alt switches. The Alt release is masked so the app in front does not open its menu bar. Uses the same keyboard hook as the Win key; off in game mode and in Settings → General.
- **Search:** typing in Start widens it: results on the left with their kind (App, File, Setting, Quick link, Web search), a preview on the right with actions (Open, Run as administrator, Show in folder, Copy link), key hints at the bottom. Orion's own settings are found too.
- **Home sections:** the Stash, To-do, Notifications and Calendar titles open each one on its own (Stash as a grid). Notifications show the last two, then *View all*.
- **Calendar view:** today's events, *Add: Dentist Friday 3pm* (English or French days, today/tomorrow/demain, 15h30, 3pm, 15 dec) stored in `events.json`, and a box to paste a calendar link.
- **Memory card:** In use / Kept ready / Free, and what *in use* is made of (Programs vs Windows itself), then the apps using the most. *Kept ready* is the system cache (Windows hands it back at once when needed), so it is close to, not exactly, Task Manager's *Cached*.
- **Wallpaper pill:** right of the apps. Rest on it to see the current wallpaper; click to pick one of Windows' own wallpapers or *Your own…*; right-click for its menu.
- **Apps shown:** the apps island keeps the most recently used apps (10 by default, Settings → Islands).
- **Settings:** the gear in the home panel, or right-click an island → *Orion settings*. They hang from the pill in the bar's colours; Esc or × folds them back. *Find a setting* (Ctrl+F) jumps to the page. Pages: General (start with Windows, name, replace the taskbar, keep windows below the bar, Orion Start, Orion Alt+Tab), Islands (peek on hover, tray icons, memory island, wallpaper pill, apps shown, do not disturb), Appearance (wallpaper colours, accent), Home panel (list or tiles, sections, weather town and units, timer/focus presets), Search (web engine, quick links), Games (game mode, game list), Notifications (do not disturb, Stash alerts, how long they stay), Privacy (what goes online; clear the Stash), Shortcuts (every key and gesture), About (updates, the config file, the logs). Appearance also has clock hours (automatic/12/24), seconds, space between islands and the start-up animation; Islands has how soon peeks open. Changes save and apply at once. Start with Windows adds `Orion` under `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`, pointing at `orion-guard.exe`.
- **Start:** the Windows logo opens Orion's Start: type to search apps (the last result searches the web; `yt lofi`, `wiki x`, `maps x`, `gh x` search that site; add your own in Settings → Search) (↑/↓ and Enter, Esc to clear or close), pinned apps (your taskbar pins), All apps, recent files, and lock/sleep/restart/shut down (restart and shut down need a second click within 3 s). Right-click the logo for the Windows Start menu, or untick *Use Orion's Start*. A tap of the Win key opens Orion's Start (Win+other keys work as usual). This uses a low-level keyboard hook, which is removed in game mode and when *Use Orion's Start* is off.
- **Right-click** any island, the Start button or an app for its menu (settings, do not disturb, hide for 8 s, show/hide taskbar, quit; Task Manager; date/time and weather town; pin/unpin, new window, close).
- **Weather:** right-click the date island → *Set weather town…* opens Settings → Home panel; type the town and press Enter. Data from Open-Meteo (only the town name and its coordinates are sent).
- **Notifications:** Windows asks once whether Orion may read notifications. If refused, the panel shows a card that opens the setting.
- **Waveform:** moves only while sound actually comes out of the speakers (default output's peak meter); still otherwise.
- **Colours:** islands are a dark version of the wallpaper's main colour (the hue covering the most area), and fade when the wallpaper changes.
- Panic button: `orion-guard.exe --restore` (or `orion.exe --restore`) puts the taskbar back.
- Config: `%APPDATA%\Orion\config.toml` (created on first run; edits apply live). Logs: `%LOCALAPPDATA%\Orion\logs\`.
- Renderer: default is femtovg (OpenGL). If the bar has a black background instead of being transparent, try `set SLINT_BACKEND=winit-software` before starting.

## Updates
Orion checks this repository's latest GitHub release 20 s after start and every 6 hours (Settings → About → *Update automatically*; *Check for updates* checks now). A newer version's `orion.exe` and `orion-guard.exe` are downloaded to `%LOCALAPPDATA%\Orion\update\` in the background and the pill says so. *Restart to update* (About, or right-click the pill) swaps the files (the running ones are renamed `.old` and removed next start; any failure puts the old ones back) and the guard starts the new Orion (exit code 75). Only GitHub's public release API is contacted; nothing about you is sent.

Publishing a release: tag `vX.Y.Z` matching `version` in `Cargo.toml`, attach `orion.exe` and `orion-guard.exe` as assets, not a pre-release.

## Game mode
Overlay hides when Windows reports a fullscreen app/presentation, or when the foreground exe is in `[game_mode] exe_names`. It leaves after three clear seconds. In game mode the keyboard hook (Win key, Alt+Tab) is uninstalled, so nothing is hooked or injected for input; the only hook left is the WinEvent one on Explorer's process.

## Previewing the UI without Windows
`tools/preview` renders the Slint UI to PNG frames with the software renderer (any OS):
`cd tools/preview && cargo run --release -- <background.png> <out-dir> [scene-prefix]`

One scene per interaction (start-up, hover peeks, click cards, every right-click menu, home views, search, settings, Alt+Tab). `python3 tools/preview/sheet.py <out-dir> sheet.png` puts them all on one contact sheet.

## Not built yet
Bar at the bottom, frosted glass, widgets, Alt+C for the AI chat, streaming replies, Fluent icons, file search in Start, typing to filter in Alt+Tab, installer.
