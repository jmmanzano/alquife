//! Error types for alquife

#![allow(dead_code)]

use thiserror::Error;

/// Main error type for alquife
#[derive(Error, Debug)]
pub enum Error {
    #[error("Configuration error: {0}")]
    Config(#[from] ConfigError),

    #[error("Subsonic API error: {0}")]
    Subsonic(#[from] SubsonicError),

    #[error("Audio playback error: {0}")]
    Audio(#[from] AudioError),

    #[error("UI error: {0}")]
    Ui(#[from] UiError),

    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),
}

/// Configuration-related errors
#[derive(Error, Debug)]
pub enum ConfigError {
    #[error("Config file not found at {path}")]
    NotFound { path: String },

    #[error("Failed to parse config: {0}")]
    Parse(#[from] toml::de::Error),

    #[error("Failed to serialize config: {0}")]
    Serialize(#[from] toml::ser::Error),

    #[error("Missing required field: {field}")]
    MissingField { field: String },

    #[error("Invalid URL: {url}")]
    InvalidUrl { url: String },

    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),
}

/// Subsonic API errors
#[derive(Error, Debug)]
pub enum SubsonicError {
    #[error("HTTP request failed: {0}")]
    Http(#[source] reqwest::Error),

    #[error("API error {code}: {message}")]
    Api { code: i32, message: String },

    #[error("Authentication failed")]
    AuthFailed,

    #[error("Server not configured")]
    NotConfigured,

    #[error("Failed to parse response: {0}")]
    Parse(String),

    #[error("URL parse error: {0}")]
    UrlParse(#[from] url::ParseError),
}

impl From<reqwest::Error> for SubsonicError {
    /// The URL is left out: it carries the user's credentials, and these errors end up
    /// in the log and on screen.
    fn from(e: reqwest::Error) -> Self {
        Self::Http(e.without_url())
    }
}

/// Audio playback errors
#[derive(Error, Debug)]
pub enum AudioError {
    #[error("FFmpeg not running")]
    FfmpegNotRunning,

    #[error("Failed to initialize audio: {0}")]
    AudioInit(String),

    #[error("FFmpeg error: {0}")]
    FfmpegError(String),

    #[error("PipeWire command failed: {0}")]
    PipeWire(String),

    #[error("Queue is empty")]
    QueueEmpty,

    #[error("Invalid queue index: {index}")]
    InvalidIndex { index: usize },

    #[error("JSON serialization error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),
}

/// UI-related errors
#[derive(Error, Debug)]
pub enum UiError {
    #[error("Terminal initialization failed: {0}")]
    TerminalInit(std::io::Error),

    #[error("Render error: {0}")]
    Render(std::io::Error),

    #[error("Input error: {0}")]
    Input(std::io::Error),
}

/// Result type alias using our Error
pub type Result<T> = std::result::Result<T, Error>;
