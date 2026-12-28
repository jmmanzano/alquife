//! Configuration loading and management

pub mod paths;
pub mod equalizer;

use serde::{Deserialize, Serialize};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use tracing::{debug, info, warn};

use crate::error::ConfigError;

/// Main application configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    /// Subsonic server base URL
    #[serde(rename = "BaseURL", default)]
    pub base_url: String,

    /// Username for authentication
    #[serde(rename = "Username", default)]
    pub username: String,

    /// Password for authentication
    #[serde(rename = "Password", default)]
    pub password: String,

    /// UI Theme name
    #[serde(rename = "Theme", default)]
    pub theme: String,

    /// Enable automatic queue extension with similar songs
    #[serde(rename = "NonStopMode", default)]
    pub non_stop_mode: bool,
    #[serde(rename = "AudioBackend", default)]
    pub audio_backend: String,
    #[serde(rename = "EqualizerEnabled", default)]
    pub equalizer_enabled: bool,
    #[serde(rename = "EqualizerPreset", default = "Config::default_equalizer_preset")]
    pub equalizer_preset: String,
    /// Enable desktop notifications when a song changes
    #[serde(rename = "Notifications", default)]
    pub notifications_enabled: bool,
    /// Audio output device name (e.g., "Echo Dot (Stereo)")
    #[serde(rename = "AudioOutputDevice", default)]
    pub audio_output_device: Option<String>,
    /// Enable automatic update checks
    #[serde(rename = "AutoUpdateEnabled", default = "Config::default_auto_update")]
    pub auto_update_enabled: bool,
    /// Show album artwork on the queue page.
    #[serde(rename = "ShowCoverArt", default = "Config::default_show_cover_art")]
    pub show_cover_art: bool,
    /// Maximum song cache size in GB (0 disables the cache).
    #[serde(rename = "CacheSizeGB", default = "Config::default_cache_size_gb", deserialize_with = "deserialize_cache_size")]
    pub cache_size_gb: u8,
    #[serde(rename = "RadioBrowserEnabled", default)]
    pub radio_browser_enabled: bool,
    /// Gain in dB applied before the equalizer bands
    #[serde(rename = "EqualizerPreamp", default = "Config::default_equalizer_preamp")]
    pub equalizer_preamp: f32,
    /// Start the queue again when it ends
    #[serde(rename = "RepeatQueue", default)]
    pub repeat_queue: bool,
    /// Graphical interface: file name of the skin, inside the skins folder (empty = the one of Alquife)
    #[serde(rename = "GuiSkin", default)]
    pub gui_skin: String,
    /// Graphical interface: size of each skin pixel (0 = choose it from the screen)
    #[serde(rename = "GuiScale", default)]
    pub gui_scale: u8,
    /// Graphical interface: size of each skin pixel the last time, to open the window with it
    #[serde(rename = "GuiUnit", default)]
    pub gui_unit: f32,
    /// Graphical interface: Winamp panels instead of the look of the library
    #[serde(rename = "GuiClassic", default)]
    pub gui_classic: bool,
    /// Graphical interface: size of the window, in skin pixels (0 = default)
    #[serde(rename = "GuiWidth", default)]
    pub gui_width: u32,
    #[serde(rename = "GuiHeight", default)]
    pub gui_height: u32,
    #[serde(rename = "GuiShowEqualizer", default = "Config::default_true")]
    pub gui_show_equalizer: bool,
    #[serde(rename = "GuiShowPlaylist", default = "Config::default_true")]
    pub gui_show_playlist: bool,
    /// Graphical interface: height of the playlist, in skin pixels
    #[serde(rename = "GuiPlaylistHeight", default)]
    pub gui_playlist_height: u32,
    /// File this config was loaded from, where changes are saved (None = default location)
    #[serde(skip)]
    pub path: Option<PathBuf>,
}

fn deserialize_cache_size<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<u8, D::Error> {
    let size = u8::deserialize(deserializer)?;
    if size > 5 {
        return Err(serde::de::Error::custom("CacheSizeGB must be between 0 and 5"));
    }
    Ok(size)
}

impl Default for Config {
    fn default() -> Self {
        Self {
            base_url: String::new(), username: String::new(), password: String::new(),
            theme: String::new(), non_stop_mode: false, audio_backend: String::new(),
            equalizer_enabled: false, equalizer_preset: String::new(),
            notifications_enabled: false, audio_output_device: None,
            auto_update_enabled: false, show_cover_art: true, cache_size_gb: 1, radio_browser_enabled: false, path: None,
            equalizer_preamp: equalizer::EQ_PREAMP_DB, repeat_queue: false, gui_skin: String::new(), gui_scale: 0, gui_unit: 0.0,
            gui_classic: false, gui_width: 0, gui_height: 0,
            gui_show_equalizer: true, gui_show_playlist: true, gui_playlist_height: 0,
        }
    }
}

impl Config {
    fn default_equalizer_preset() -> String {
        "Flat".to_string()
    }

    fn default_true() -> bool { true }

    fn default_equalizer_preamp() -> f32 { equalizer::EQ_PREAMP_DB }

    fn default_auto_update() -> bool {
        true
    }

    fn default_show_cover_art() -> bool { true }

    fn default_cache_size_gb() -> u8 { 1 }

    /// Create a new empty config
    pub fn new() -> Self {
        Self::default()
    }

    /// Load config from the default location
    pub fn load_default() -> Result<Self, ConfigError> {
        let path = paths::config_file().ok_or_else(|| ConfigError::NotFound {
            path: "default config location".to_string(),
        })?;

        if path.exists() {
            Self::load_from_file(&path)
        } else {
            info!("No config file found at {}, using defaults", path.display());
            Ok(Self::new())
        }
    }

    /// Load config from a specific file
    pub fn load_from_file(path: &Path) -> Result<Self, ConfigError> {
        debug!("Loading config from {}", path.display());

        if !path.exists() {
            return Err(ConfigError::NotFound {
                path: path.display().to_string(),
            });
        }

        let contents = std::fs::read_to_string(path)?;
        let mut config: Config = toml::from_str(&contents)?;
        config.path = Some(path.to_path_buf());

        debug!("Config loaded successfully");
        Ok(config)
    }

    /// Load the default config, keeping a copy of a file that cannot be read so that
    /// saving the settings later does not destroy it. Returns the message to show.
    pub fn load_default_or_backup() -> (Self, Option<String>) {
        match Self::load_default() {
            Ok(config) => (config, None),
            Err(e) => {
                warn!("Could not load the config: {}", e);
                let message = match paths::config_file().map(|path| Self::back_up(&path)) {
                    Some(Ok(copy)) => format!("Invalid config, using defaults. Your file was copied to {}", copy.display()),
                    _ => format!("Invalid config, using defaults: {}", e),
                };
                (Self::new(), Some(message))
            }
        }
    }

    fn back_up(path: &Path) -> std::io::Result<PathBuf> {
        let copy = path.with_extension("toml.invalid");
        std::fs::copy(path, &copy)?;
        Ok(copy)
    }

    /// Save config to the file it was loaded from, or to the default location
    pub fn save(&self) -> Result<(), ConfigError> {
        let path = self.path.clone().or_else(paths::config_file).ok_or_else(|| ConfigError::NotFound {
            path: "default config location".to_string(),
        })?;

        self.save_to_file(&path)
    }

    /// Save config to a specific file
    pub fn save_to_file(&self, path: &Path) -> Result<(), ConfigError> {
        debug!("Saving config to {}", path.display());

        // Ensure parent directory exists
        if let Some(parent) = path.parent() {
            if !parent.exists() {
                std::fs::create_dir_all(parent)?;
            }
        }

        let contents = toml::to_string_pretty(self)?;
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options.open(path)?;
        // The file holds the password: only its owner may read it, even if it already existed
        #[cfg(unix)]
        file.set_permissions(std::os::unix::fs::PermissionsExt::from_mode(0o600))?;
        file.write_all(contents.as_bytes())?;

        info!("Config saved to {}", path.display());
        Ok(())
    }

    /// Check if the config has valid server settings
    pub fn is_configured(&self) -> bool {
        !self.base_url.is_empty() && !self.username.is_empty() && !self.password.is_empty()
    }

    /// Validate the config
    #[allow(dead_code)]
    pub fn validate(&self) -> Result<(), ConfigError> {
        if self.base_url.is_empty() {
            return Err(ConfigError::MissingField {
                field: "BaseURL".to_string(),
            });
        }

        // Validate URL format
        if url::Url::parse(&self.base_url).is_err() {
            return Err(ConfigError::InvalidUrl {
                url: self.base_url.clone(),
            });
        }

        if self.username.is_empty() {
            warn!("Username is empty");
        }

        if self.password.is_empty() {
            warn!("Password is empty");
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use tempfile::NamedTempFile;

    #[test]
    fn test_config_parse() {
        let toml_content = r#"
BaseURL = "https://example.com"
Username = "testuser"
Password = "testpass"
"#;

        let mut file = NamedTempFile::new().unwrap();
        file.write_all(toml_content.as_bytes()).unwrap();

        let config = Config::load_from_file(file.path()).unwrap();
        assert_eq!(config.base_url, "https://example.com");
        assert_eq!(config.username, "testuser");
        assert_eq!(config.password, "testpass");
        assert!(config.show_cover_art);
    }

    #[test]
    fn saves_to_the_file_it_was_loaded_from() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("other.toml");
        std::fs::write(&path, "Username = \"ana\"").unwrap();
        let mut config = Config::load_from_file(&path).unwrap();
        config.theme = "Nord".into();
        config.save().unwrap();
        let saved = Config::load_from_file(&path).unwrap();
        assert_eq!((saved.username.as_str(), saved.theme.as_str()), ("ana", "Nord"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        }
    }

    #[test]
    fn invalid_file_is_copied() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, "CacheSizeGB = 9").unwrap();
        let copy = Config::back_up(&path).unwrap();
        assert_eq!(std::fs::read_to_string(copy).unwrap(), "CacheSizeGB = 9");
    }

    #[test]
    fn cover_setting_round_trips() {
        let mut config = Config::new();
        assert!(config.show_cover_art);
        config.show_cover_art = false;
        let serialized = toml::to_string(&config).unwrap();
        let loaded: Config = toml::from_str(&serialized).unwrap();
        assert!(!loaded.show_cover_art);
    }

    #[test]
    fn radio_browser_is_opt_in_and_persisted() {
        let mut config: Config = toml::from_str("").unwrap();
        assert!(!config.radio_browser_enabled);
        config.radio_browser_enabled = true;
        let loaded: Config = toml::from_str(&toml::to_string(&config).unwrap()).unwrap();
        assert!(loaded.radio_browser_enabled);
    }

    #[test]
    fn cache_size_defaults_and_validates_range() {
        let default: Config = toml::from_str("").unwrap();
        assert_eq!(default.cache_size_gb, 1);
        for size in 0..=5 {
            let config: Config = toml::from_str(&format!("CacheSizeGB = {size}")).unwrap();
            assert_eq!(config.cache_size_gb, size);
            let roundtrip: Config = toml::from_str(&toml::to_string(&config).unwrap()).unwrap();
            assert_eq!(roundtrip.cache_size_gb, size);
        }
        assert!(toml::from_str::<Config>("CacheSizeGB = 6").is_err());
        assert!(toml::from_str::<Config>("CacheSizeGB = -1").is_err());
    }

    #[test]
    fn test_is_configured() {
        let mut config = Config::new();
        assert!(!config.is_configured());

        config.base_url = "https://example.com".to_string();
        config.username = "user".to_string();
        config.password = "pass".to_string();
        assert!(config.is_configured());
    }
}
