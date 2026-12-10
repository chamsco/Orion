use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Config {
    pub shell: ShellConfig,
    pub apps: AppsConfig,
    pub game_mode: GameModeConfig,
    pub appearance: AppearanceConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ShellConfig {
    /// Reserve a strip at the top of every monitor (AppBar) so maximised
    /// windows start below the islands.
    pub reserve_top: bool,
    /// Hide the Windows taskbar. Off by default: you turn it on once you
    /// trust the guard process restores it.
    pub hide_taskbar: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct AppsConfig {
    /// Full paths of executables pinned to the apps island, in order.
    pub pinned: Vec<String>,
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
}

impl Default for Config {
    fn default() -> Self {
        Self {
            shell: ShellConfig::default(),
            apps: AppsConfig::default(),
            game_mode: GameModeConfig::default(),
            appearance: AppearanceConfig::default(),
        }
    }
}
impl Default for ShellConfig {
    fn default() -> Self {
        Self { reserve_top: true, hide_taskbar: false }
    }
}
impl Default for AppsConfig {
    fn default() -> Self {
        Self { pinned: Vec::new() }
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
        Self { wallpaper_colors: true, accent: "#8ab4ff".into() }
    }
}

impl Config {
    pub fn parse(s: &str) -> Result<Self, toml::de::Error> {
        toml::from_str(s)
    }

    /// Load from `path`; a missing file writes the defaults, a broken file
    /// falls back to defaults (and is left untouched so you can fix it).
    pub fn load_or_default(path: &Path) -> Self {
        match std::fs::read_to_string(path) {
            Ok(s) => Self::parse(&s).unwrap_or_else(|e| {
                tracing::warn!("config {} is invalid, using defaults: {e}", path.display());
                Self::default()
            }),
            Err(_) => {
                let c = Self::default();
                if let Some(dir) = path.parent() {
                    let _ = std::fs::create_dir_all(dir);
                }
                if let Ok(s) = toml::to_string_pretty(&c) {
                    let _ = std::fs::write(path, s);
                }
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
    fn defaults_round_trip() {
        let c = Config::default();
        let s = toml::to_string_pretty(&c).unwrap();
        assert_eq!(Config::parse(&s).unwrap(), c);
    }

    #[test]
    fn partial_file_fills_defaults() {
        let c = Config::parse("[shell]\nhide_taskbar = true\n").unwrap();
        assert!(c.shell.hide_taskbar);
        assert!(c.shell.reserve_top);
        assert!(c.game_mode.enabled);
    }

    #[test]
    fn hex() {
        assert_eq!(parse_hex_color("#8ab4ff"), Some((0x8a, 0xb4, 0xff)));
        assert_eq!(parse_hex_color("8ab4ff"), None);
    }
}
