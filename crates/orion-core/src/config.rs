use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Config {
    /// File format version. Older files are migrated on load.
    pub version: u32,
    pub shell: ShellConfig,
    pub apps: AppsConfig,
    pub game_mode: GameModeConfig,
    pub appearance: AppearanceConfig,
    pub weather: WeatherConfig,
    pub panel: PanelConfig,
    pub search: SearchConfig,
    pub calendar: CalendarConfig,
    pub ai: AiConfig,
    pub widgets: WidgetsConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct WidgetsConfig {
    /// The Claude plan usage pill, right of the apps.
    pub claude_usage: bool,
    /// Show made-up figures (marked "Sample data") instead of real ones.
    pub sample: bool,
    /// Teleprompter: speech language tag ("" = Windows' own, "en-US", "fr-FR").
    pub prompter_language: String,
    /// Ctrl+Alt+P opens it, Ctrl+Alt+Down / Up move through the script.
    pub prompter_hotkeys: bool,
}

impl Default for WidgetsConfig {
    fn default() -> Self {
        Self { claude_usage: true, sample: false, prompter_language: String::new(), prompter_hotkeys: true }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct AiConfig {
    /// "claude" or "chatgpt"
    pub provider: String,
    /// Anthropic model id
    pub claude_model: String,
    /// OpenAI model id (Chat Completions)
    pub openai_model: String,
}

impl Default for AiConfig {
    fn default() -> Self {
        Self { provider: "claude".into(), claude_model: "claude-opus-5-5".into(), openai_model: "chat-latest".into() }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct CalendarConfig {
    /// Secret iCal (.ics) addresses. Treat them like passwords.
    pub links: Vec<String>,
    /// Minutes before an event that the pill says it is coming; 0 = never.
    pub heads_up: u32,
    /// Weeks start on Sunday (default Monday).
    pub sunday_first: bool,
}

impl Default for CalendarConfig {
    fn default() -> Self {
        Self { links: Vec::new(), heads_up: 30, sunday_first: false }
    }
}

/// Bumped when a default changes in a way old files must pick up.
pub const CONFIG_VERSION: u32 = 4;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ShellConfig {
    /// Reserve a strip at the top of every monitor (AppBar) so maximised
    /// windows start below the islands.
    pub reserve_top: bool,
    /// Hide the Windows taskbar while Orion runs (Orion replaces it). The
    /// guard puts it back after any exit.
    pub hide_taskbar: bool,
    /// The Start button opens Orion's own Start (search, pinned, recent).
    /// Off: it opens the Windows Start menu.
    pub orion_start: bool,
    /// Alt+Tab opens Orion's window switcher (off in game mode).
    pub alt_tab: bool,
    /// Use the admin helper so hover, Alt+Tab and the Win key also work
    /// over admin apps (installed once with a Windows prompt).
    pub admin_helper: bool,
    /// Look for new versions on GitHub and download them in the background.
    pub auto_update: bool,
    /// Resting the pointer on an island shows a small peek. Off: only a
    /// click opens anything.
    pub peek_on_hover: bool,
    /// Orion hosts the apps' tray icons (Background in the home panel).
    pub tray_icons: bool,
    /// Orion takes the volume keys so the Windows volume pop-up stays away.
    pub hide_volume_osd: bool,
    /// The bar slips off the top of the screen when the pointer is away and
    /// comes back when it touches the top edge.
    pub auto_hide: bool,
    /// The bar and everything that opens from it sit at the bottom edge
    /// of the screen, like the Windows taskbar.
    pub dock_bottom: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct AppsConfig {
    /// Full paths of executables pinned to the apps island, in order.
    pub pinned: Vec<String>,
    /// Show the Windows taskbar's pinned apps (until the bar's own list is
    /// changed from its menu, which copies them into `pinned`).
    pub from_taskbar: bool,
    /// At most this many apps on the island: the most recently used ones
    /// (0: all of them).
    pub max_shown: u32,
    /// Executable file names (lowercase) that never show on the island, such
    /// as launchers that live in their own window.
    pub hidden: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct GameModeConfig {
    pub enabled: bool,
    /// Extra executable names (lowercase, e.g. "valorant-win64-shipping.exe")
    /// that always trigger game mode when they own the foreground window,
    /// fullscreen or not.
    pub exe_names: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct AppearanceConfig {
    /// Tint the islands from the desktop wallpaper.
    pub wallpaper_colors: bool,
    /// Fallback accent as #rrggbb.
    pub accent: String,
    /// Name in the greeting. Empty: your Windows first name.
    pub name: String,
    /// Show the memory island.
    pub show_memory: bool,
    /// Show the wallpaper pill right of the apps.
    pub show_wallpaper: bool,
    /// Pictures you added to the wallpaper picker.
    pub wallpapers: Vec<String>,
    /// Clock hours: "auto" (as Windows shows them), "12" or "24".
    pub clock_hours: String,
    pub clock_seconds: bool,
    /// Space between the islands: "tight", "normal" or "roomy".
    pub spacing: String,
    /// Islands bud off the pill when Orion starts.
    pub startup_animation: bool,
    /// How soon a peek opens under the pointer: "quick", "normal", "relaxed".
    pub peek_speed: String,
    /// App icons grow under the pointer and the island dips below them.
    pub magnify: bool,
    /// How big everything is drawn: "small", "normal", "large", "larger".
    pub size: String,
    /// "dark", "light", or "auto" (as Windows shows its apps).
    pub theme: String,
    /// How strongly the wallpaper tints the islands: "subtle" or "rich"
    /// (off is `wallpaper_colors = false`).
    pub tint: String,
    /// Frosted glass under the open panels, where Windows allows it.
    pub glass: bool,
    /// A frosted strip from edge to edge behind the islands.
    pub glass_bar: bool,
    /// Frosted glass (v0.0.16 on): one setting, the frosted strip behind
    /// the bar. The islands stay solid. Off by default. (`glass` and
    /// `glass_bar` are old and no longer read.)
    pub frosted: bool,
    /// Island colour: "main" (a dark shade of the wallpaper's main colour)
    /// or "behind" (the colour right behind the islands, darkened).
    pub island_color: String,
    /// Liquid joins: peeks and cards stay joined to their island by a
    /// liquid neck, and islands that touch flow into each other.
    pub liquid: bool,
}

impl AppearanceConfig {
    /// The factor every window is drawn at, on top of the screen's own scale.
    pub fn size_factor(&self) -> f32 {
        match self.size.as_str() {
            "small" => 0.9,
            "large" => 1.12,
            "larger" => 1.25,
            _ => 1.0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct WeatherConfig {
    /// Town for the weather, e.g. "Paris". Empty: no weather.
    pub town: String,
    /// "celsius" or "fahrenheit".
    pub units: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct PanelConfig {
    /// Do not pop the pill open for new notifications.
    pub do_not_disturb: bool,
    /// Timer presets in minutes.
    pub timer_presets: Vec<u32>,
    /// Focus session presets in minutes.
    pub focus_presets: Vec<u32>,
    /// "list" (one long scrolling list) or "tiles" (compact tiles that
    /// open a section each).
    pub layout: String,
    pub show_media: bool,
    pub show_stash: bool,
    pub show_todo: bool,
    pub show_notifs: bool,
    pub show_calendar: bool,
    /// Tell me in the pill when a screenshot or download lands in the Stash.
    pub stash_alerts: bool,
    /// Seconds a notification stays in the pill.
    pub alert_seconds: u32,
    /// Synced lyrics under the music (LRCLIB).
    pub lyrics: bool,
    /// The sung part of the line lights up word by word (still rough on
    /// some songs, so off by default).
    pub lyrics_follow: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct SearchConfig {
    /// Web search for Start: "google", "duckduckgo", "bing" or "brave".
    pub engine: String,
    /// Typing `key words` in Start searches that site, e.g. `yt lofi`.
    pub quick_links: Vec<QuickLink>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct QuickLink {
    pub key: String,
    pub name: String,
    /// `{q}` is replaced by the search words.
    pub url: String,
}

impl QuickLink {
    pub fn new(key: &str, name: &str, url: &str) -> Self {
        Self { key: key.into(), name: name.into(), url: url.into() }
    }
}

impl SearchConfig {
    pub fn engine_url(&self) -> &'static str {
        match self.engine.as_str() {
            "duckduckgo" => "https://duckduckgo.com/?q={q}",
            "bing" => "https://www.bing.com/search?q={q}",
            "brave" => "https://search.brave.com/search?q={q}",
            _ => "https://www.google.com/search?q={q}",
        }
    }
    pub fn engine_name(&self) -> &'static str {
        match self.engine.as_str() {
            "duckduckgo" => "DuckDuckGo",
            "bing" => "Bing",
            "brave" => "Brave",
            _ => "Google",
        }
    }
}

/// Percent-encode search words for a URL query.
pub fn url_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

impl Default for SearchConfig {
    fn default() -> Self {
        Self {
            engine: "google".into(),
            quick_links: vec![
                QuickLink::new("yt", "YouTube", "https://www.youtube.com/results?search_query={q}"),
                QuickLink::new("wiki", "Wikipedia", "https://en.wikipedia.org/w/index.php?search={q}"),
                QuickLink::new("maps", "Google Maps", "https://www.google.com/maps/search/{q}"),
                QuickLink::new("gh", "GitHub", "https://github.com/search?q={q}"),
            ],
        }
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            version: CONFIG_VERSION,
            shell: ShellConfig::default(),
            apps: AppsConfig::default(),
            game_mode: GameModeConfig::default(),
            appearance: AppearanceConfig::default(),
            weather: WeatherConfig::default(),
            panel: PanelConfig::default(),
            search: SearchConfig::default(),
            calendar: CalendarConfig::default(),
            ai: AiConfig::default(),
            widgets: WidgetsConfig::default(),
        }
    }
}
impl Default for ShellConfig {
    fn default() -> Self {
        Self { reserve_top: true, hide_taskbar: true, orion_start: true, alt_tab: true, admin_helper: false, auto_update: true, peek_on_hover: true, tray_icons: true, hide_volume_osd: true, auto_hide: false, dock_bottom: false }
    }
}
impl Default for AppsConfig {
    fn default() -> Self {
        Self { pinned: Vec::new(), from_taskbar: true, max_shown: 10, hidden: vec!["raycast.exe".into()] }
    }
}
impl Default for GameModeConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            exe_names: vec![
                "valorant-win64-shipping.exe".into(),
                "vgc.exe".into(),
                "deadlock.exe".into(),
                "cs2.exe".into(),
            ],
        }
    }
}
impl Default for AppearanceConfig {
    fn default() -> Self {
        Self {
            wallpaper_colors: true,
            accent: "#8ab4ff".into(),
            name: String::new(),
            show_memory: true,
            show_wallpaper: true,
            wallpapers: Vec::new(),
            clock_hours: "auto".into(),
            clock_seconds: false,
            spacing: "normal".into(),
            startup_animation: true,
            peek_speed: "normal".into(),
            magnify: true,
            size: "normal".into(),
            theme: "dark".into(),
            tint: "subtle".into(),
            glass: true,
            glass_bar: false,
            frosted: false,
            island_color: "behind".into(),
            liquid: true,
        }
    }
}
impl Default for WeatherConfig {
    fn default() -> Self {
        Self { town: String::new(), units: "celsius".into() }
    }
}
impl Default for PanelConfig {
    fn default() -> Self {
        Self {
            do_not_disturb: false,
            timer_presets: vec![5, 10, 25, 45],
            focus_presets: vec![25, 50, 90],
            layout: "tiles".into(),
            show_media: true,
            show_stash: true,
            show_todo: true,
            show_notifs: true,
            show_calendar: true,
            stash_alerts: true,
            alert_seconds: 5,
            lyrics: true,
            lyrics_follow: false,
        }
    }
}

impl Config {
    /// Parse and migrate.
    pub fn parse(s: &str) -> Result<Self, toml::de::Error> {
        Self::parse_migrating(s).map(|(c, _)| c)
    }

    /// Parse; the flag says the file was older and has been migrated.
    pub fn parse_migrating(s: &str) -> Result<(Self, bool), toml::de::Error> {
        #[derive(Deserialize)]
        struct V {
            version: Option<u32>,
        }
        let v: V = toml::from_str(s)?;
        let mut c: Config = toml::from_str(s)?;
        c.version = v.version.unwrap_or(0); // files without it predate v3
        let migrated = c.migrate();
        Ok((c, migrated))
    }

    /// Returns true if anything changed.
    pub fn migrate(&mut self) -> bool {
        if self.version >= CONFIG_VERSION {
            return false;
        }
        if self.version < 3 {
            // v3: Orion replaces the taskbar by default.
            self.shell.hide_taskbar = true;
        }
        if self.version < 4 {
            // v4 (0.8): the home panel is tiles you click into, like Oriel's.
            self.panel.layout = "tiles".into();
        }
        self.version = CONFIG_VERSION;
        true
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let s = toml::to_string_pretty(self).map_err(std::io::Error::other)?;
        let tmp = path.with_extension("toml.tmp");
        std::fs::write(&tmp, s)?;
        std::fs::rename(&tmp, path)
    }

    /// Load from `path`; a missing file writes the defaults, a broken file
    /// falls back to defaults (and is left untouched so you can fix it).
    pub fn load_or_default(path: &Path) -> Self {
        match std::fs::read_to_string(path) {
            Ok(s) => match Self::parse_migrating(&s) {
                Ok((c, migrated)) => {
                    if migrated {
                        tracing::info!("config migrated to v{CONFIG_VERSION}");
                        let _ = c.save(path);
                    }
                    c
                }
                Err(e) => {
                    tracing::warn!("config {} is invalid, using defaults: {e}", path.display());
                    Self::default()
                }
            },
            Err(_) => {
                let c = Self::default();
                let _ = c.save(path);
                c
            }
        }
    }
}

/// `%APPDATA%\Orion` on Windows, `~/.config/orion` elsewhere.
pub fn config_dir() -> PathBuf {
    if let Some(p) = std::env::var_os("APPDATA") {
        return PathBuf::from(p).join("Orion");
    }
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    home.join(".config").join("orion")
}

pub fn config_path() -> PathBuf {
    config_dir().join("config.toml")
}

pub fn parse_hex_color(s: &str) -> Option<(u8, u8, u8)> {
    let s = s.strip_prefix('#')?;
    if s.len() != 6 {
        return None;
    }
    let v = u32::from_str_radix(s, 16).ok()?;
    Some(((v >> 16) as u8, (v >> 8) as u8, v as u8))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_file_gets_new_defaults() {
        let c = Config::parse("version = 3\n[shell]\nreserve_top = false\n").unwrap();
        assert!(!c.shell.reserve_top);
        assert!(c.shell.peek_on_hover);
        assert_eq!(c.panel.layout, "tiles");
        let (m, changed) = Config::parse_migrating("version = 3\n[panel]\nlayout = \"list\"\n").unwrap();
        assert!(changed);
        assert_eq!(m.panel.layout, "tiles");
        assert_eq!(c.search.quick_links.len(), 4);
    }

    #[test]
    fn encodes_search_words() {
        assert_eq!(url_encode("lo fi & café"), "lo+fi+%26+caf%C3%A9");
    }

    #[test]
    fn defaults_round_trip() {
        let c = Config::default();
        let s = toml::to_string_pretty(&c).unwrap();
        assert_eq!(Config::parse(&s).unwrap(), c);
    }

    #[test]
    fn partial_file_fills_defaults() {
        let c = Config::parse("version = 3\n[shell]\nhide_taskbar = false\n").unwrap();
        assert!(!c.shell.hide_taskbar);
        assert!(c.shell.reserve_top);
        assert!(c.game_mode.enabled);
        assert!(c.appearance.show_memory);
    }

    #[test]
    fn old_files_migrate_to_hidden_taskbar() {
        let c = Config::parse("[shell]\nhide_taskbar = false\n").unwrap();
        assert!(c.shell.hide_taskbar);
        assert_eq!(c.version, CONFIG_VERSION);
    }

    #[test]
    fn hex() {
        assert_eq!(parse_hex_color("#8ab4ff"), Some((0x8a, 0xb4, 0xff)));
        assert_eq!(parse_hex_color("8ab4ff"), None);
    }
}
