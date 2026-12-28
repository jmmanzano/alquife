//! Shared application state

use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::RwLock;

use ratatui::layout::Rect;

use crate::config::Config;
use crate::config::equalizer::EqualizerPreset;
use crate::subsonic::models::{Album, Artist, Child, InternetRadioStation, Playlist};
use crate::ui::theme::{ThemeColors, ThemeData};

/// Current page in the application
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Page {
    #[default]
    Artists,
    Queue,
    Playlists,
    Radio,
    Server,
    Settings,
    Equalizer,
    AudioDevices,
}

impl Page {
    pub fn from_index(index: usize) -> Self {
        match index {
            0 => Page::Artists,
            1 => Page::Queue,
            2 => Page::Playlists,
            3 => Page::Radio,
            4 => Page::Server,
            5 => Page::Settings,
            6 => Page::Equalizer,
            7 => Page::AudioDevices,
            _ => Page::Artists,
        }
    }

    pub fn index(&self) -> usize {
        match self {
            Page::Artists => 0,
            Page::Queue => 1,
            Page::Playlists => 2,
            Page::Radio => 3,
            Page::Server => 4,
            Page::Settings => 5,
            Page::Equalizer => 6,
            Page::AudioDevices => 7,
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Page::Artists => "Artists",
            Page::Queue => "Queue",
            Page::Playlists => "Playlists",
            Page::Radio => "Radio",
            Page::Server => "Server",
            Page::Settings => "Settings",
            Page::Equalizer => "Equalizer",
            Page::AudioDevices => "Audio Out",
        }
    }

    pub fn shortcut(&self) -> &'static str {
        match self {
            Page::Artists => "F1",
            Page::Queue => "F2",
            Page::Playlists => "F3",
            Page::Radio => "F4",
            Page::Server => "F5",
            Page::Settings => "F6",
            Page::Equalizer => "F7",
            Page::AudioDevices => "F8",
        }
    }
}

/// Playback state
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PlaybackState {
    #[default]
    Stopped,
    Playing,
    Paused,
}

/// Now playing information
#[derive(Debug, Clone, Default)]
pub struct NowPlaying {
    /// Currently playing song
    pub song: Option<Child>,
    /// Playback state
    pub state: PlaybackState,
    /// Current position in seconds
    pub position: f64,
    /// Total duration in seconds
    pub duration: f64,
    /// Audio sample rate (Hz)
    pub sample_rate: Option<u32>,
    /// Audio bit depth
    pub bit_depth: Option<u32>,
    /// Audio format/codec
    pub format: Option<String>,
    /// Audio channel layout (e.g., "Stereo", "Mono", "5.1ch")
    pub channels: Option<String>,
}

impl NowPlaying {
    pub fn progress_percent(&self) -> f64 {
        if self.duration > 0.0 {
            (self.position / self.duration).clamp(0.0, 1.0)
        } else {
            0.0
        }
    }

    pub fn format_position(&self) -> String {
        format_duration(self.position)
    }

    pub fn format_duration(&self) -> String {
        format_duration(self.duration)
    }
}

/// Format duration in MM:SS or HH:MM:SS format
pub fn format_duration(seconds: f64) -> String {
    let total_secs = seconds as u64;
    let hours = total_secs / 3600;
    let mins = (total_secs % 3600) / 60;
    let secs = total_secs % 60;

    if hours > 0 {
        format!("{:02}:{:02}:{:02}", hours, mins, secs)
    } else {
        format!("{:02}:{:02}", mins, secs)
    }
}

/// Artists page state
#[derive(Debug, Clone, Default)]
pub struct ArtistsState {
    /// List of all artists
    pub artists: Vec<Artist>,
    /// Currently selected index in the tree (artists + expanded albums)
    pub selected_index: Option<usize>,
    /// Set of expanded artist IDs
    pub expanded: std::collections::HashSet<String>,
    /// Albums cached per artist ID
    pub albums_cache: std::collections::HashMap<String, Vec<Album>>,
    /// Songs in the selected album (shown in right pane)
    pub songs: Vec<Child>,
    /// Currently selected song index
    pub selected_song: Option<usize>,
    /// Artist filter text
    pub filter: String,
    /// Whether filter input is active
    pub filter_active: bool,
    /// Focus: 0 = tree, 1 = songs
    pub focus: usize,
    /// Latest album preview requested; older answers are ignored
    pub preview_request: u64,
    /// Scroll offset for the tree list (set after render)
    pub tree_scroll_offset: usize,
    /// Scroll offset for the songs list (set after render)
    pub song_scroll_offset: usize,
}

/// Queue page state
#[derive(Debug, Clone, Default)]
pub struct QueueState {
    /// Currently selected index in the queue
    pub selected: Option<usize>,
    /// Scroll offset for the queue list (set after render)
    pub scroll_offset: usize,
    /// Minimum user rating required for playback (0 = disabled).
    /// Unrated songs are always allowed.
    pub min_playback_rating: u8,
    pub cover_loading: bool,
}

/// Playlists page state
#[derive(Debug, Clone, Default)]
pub struct PlaylistsState {
    /// List of all playlists
    pub playlists: Vec<Playlist>,
    /// Currently selected playlist index
    pub selected_playlist: Option<usize>,
    /// Songs in the selected playlist
    pub songs: Vec<Child>,
    /// Currently selected song index
    pub selected_song: Option<usize>,
    /// Focus: 0 = playlists, 1 = songs
    pub focus: usize,
    /// Scroll offset for the playlists list (set after render)
    pub playlist_scroll_offset: usize,
    /// Scroll offset for the songs list (set after render)
    pub song_scroll_offset: usize,
}

/// Radio page state
#[derive(Debug, Clone, Default)]
pub struct RadioState {
    pub stations: Vec<InternetRadioStation>,
    pub browser_stations: Vec<InternetRadioStation>,
    pub browser_active: bool,
    pub browser_searching: bool,
    pub browser_query: String,
    pub browser_country: String,
    pub browser_genre: String,
    pub browser_search_fields: [String; 3],
    pub browser_search_field: usize,
    pub browser_loading: bool,
    pub browser_generation: u64,
    pub selected: Option<usize>,
    pub scroll_offset: usize,
    
    // Radio management mode
    pub edit_mode: RadioEditMode,
    pub focused_field: RadioInputField,
    pub editing_radio: Option<InternetRadioStation>,
    
    // Per-field input storage
    pub radio_name: String,
    pub radio_stream_url: String,
    pub radio_home_page_url: String,
}

impl RadioState {
    pub fn visible_stations(&self) -> &[InternetRadioStation] {
        if self.browser_active { &self.browser_stations } else { &self.stations }
    }
}

/// Radio editing mode
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RadioEditMode {
    #[default]
    Browse,
    AddNew,
    Edit,
    Delete,
}

/// Which field is focused in edit mode
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RadioInputField {
    #[default]
    Name,
    StreamUrl,
    HomePageUrl,
}

/// Audio output mode for the device selector page
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AudioOutputMode {
    #[default]
    All,
    Standard,
    Bluetooth,
}

impl AudioOutputMode {
    pub fn label(&self) -> &'static str {
        match self {
            AudioOutputMode::All => "All",
            AudioOutputMode::Standard => "Standard",
            AudioOutputMode::Bluetooth => "Bluetooth",
        }
    }
}

/// Audio Devices page state
#[derive(Debug, Clone)]
pub struct AudioDevicesState {
    /// All available audio output sinks enumerated from the OS
    pub all_sinks: Vec<crate::audio::AudioSink>,
    /// Selected output mode filter
    pub mode: AudioOutputMode,
    /// Focus: 0 = mode selector, 1 = device list
    pub focus: usize,
    /// Currently highlighted device index in the filtered list
    pub selected_index: usize,
    /// Scroll offset for the device list
    pub scroll_offset: usize,
}

impl Default for AudioDevicesState {
    fn default() -> Self {
        Self {
            all_sinks: crate::audio::list_sinks(),
            mode: AudioOutputMode::All,
            focus: 0,
            selected_index: 0,
            scroll_offset: 0,
        }
    }
}

impl AudioDevicesState {
    /// Sinks filtered by current mode
    pub fn filtered_sinks(&self) -> Vec<&crate::audio::AudioSink> {
        self.all_sinks
            .iter()
            .filter(|s| match self.mode {
                AudioOutputMode::All => true,
                AudioOutputMode::Bluetooth => s.is_bluetooth,
                AudioOutputMode::Standard => !s.is_bluetooth,
            })
            .collect()
    }

    /// Active sink name from config (if set)
    #[allow(dead_code)]
    pub fn active_sink_name<'a>(&self, config_device: Option<&'a str>) -> Option<&'a str> {
        config_device
    }
}

/// Audio backend selection (FFmpeg only)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AudioBackend {
    #[default]
    Ffmpeg,
}

impl AudioBackend {
    pub fn label(&self) -> &'static str {
        "FFmpeg"
    }
}

/// Server page state (connection settings)
#[derive(Debug, Clone, Default)]
pub struct ServerState {
    /// Currently focused field (0-4: URL, Username, Password, Test, Save)
    pub selected_field: usize,
    /// Edit values
    pub base_url: String,
    pub username: String,
    pub password: String,
    /// Status message
    pub status: Option<String>,
}

/// Settings page state
#[derive(Debug, Clone)]
pub struct SettingsState {
    /// Currently focused field (0=Theme, 1=AudioBackend, 2=NonStopMode, 3=Equalizer, 4=Notifications, 5=AutoUpdate)
    pub selected_field: usize,
    /// Available themes (Default + loaded from files)
    pub themes: Vec<ThemeData>,
    /// Index of the currently selected theme in `themes`
    pub theme_index: usize,
    /// Audio backend
    pub audio_backend: AudioBackend,
    /// Auto-extend queue with similar songs when the last song is playing
    pub non_stop_mode: bool,
    /// Equalizer enabled state
    pub equalizer_enabled: bool,
    /// Equalizer presets loaded from JSON files
    pub equalizer_presets: Vec<EqualizerPreset>,
    /// Selected equalizer preset index
    pub equalizer_preset_index: usize,
    /// Whether the user is currently editing band gains
    pub eq_editing: bool,
    /// Which band (0–9) is focused in edit mode
    pub eq_selected_band: usize,
    /// Whether the user is currently renaming the selected preset
    pub eq_renaming: bool,
    /// Text buffer used while renaming the selected preset
    pub eq_rename_buffer: String,
    /// Desktop notifications when a song changes
    pub notifications_enabled: bool,
    /// Automatic update checks enabled
    pub auto_update_enabled: bool,
    pub show_cover_art: bool,
    pub confirm_clear_cache: bool,
}

impl Default for SettingsState {
    fn default() -> Self {
        Self {
            selected_field: 0,
            themes: vec![ThemeData::default_theme()],
            theme_index: 0,
            audio_backend: AudioBackend::default(),
            non_stop_mode: false,
            equalizer_enabled: false,
            equalizer_presets: vec![EqualizerPreset {
                name: "Flat".to_string(),
                bands: [0.0; 10],
            }],
            equalizer_preset_index: 0,
            eq_editing: false,
            eq_selected_band: 0,
            eq_renaming: false,
            eq_rename_buffer: String::new(),
            notifications_enabled: false,
            auto_update_enabled: true,
            show_cover_art: true,
            confirm_clear_cache: false,
        }
    }
}

impl SettingsState {
    /// Current theme name
    pub fn theme_name(&self) -> &str {
        &self.themes[self.theme_index].name
    }

    /// Current theme colors
    pub fn theme_colors(&self) -> &ThemeColors {
        &self.themes[self.theme_index].colors
    }

    /// Cycle to next theme
    pub fn next_theme(&mut self) {
        self.theme_index = (self.theme_index + 1) % self.themes.len();
    }

    /// Cycle to previous theme
    pub fn prev_theme(&mut self) {
        self.theme_index = (self.theme_index + self.themes.len() - 1) % self.themes.len();
    }

    /// Set theme by name, returning true if found
    pub fn set_theme_by_name(&mut self, name: &str) -> bool {
        if let Some(idx) = self.themes.iter().position(|t| t.name.eq_ignore_ascii_case(name)) {
            self.theme_index = idx;
            true
        } else {
            self.theme_index = 0; // Fall back to Default
            false
        }
    }

    pub fn equalizer_preset_name(&self) -> &str {
        &self.equalizer_presets[self.equalizer_preset_index].name
    }

    pub fn current_equalizer_preset(&self) -> &EqualizerPreset {
        &self.equalizer_presets[self.equalizer_preset_index]
    }

    pub fn current_equalizer_preset_mut(&mut self) -> &mut EqualizerPreset {
        &mut self.equalizer_presets[self.equalizer_preset_index]
    }

    pub fn next_equalizer_preset(&mut self) {
        self.equalizer_preset_index =
            (self.equalizer_preset_index + 1) % self.equalizer_presets.len();
    }

    pub fn prev_equalizer_preset(&mut self) {
        self.equalizer_preset_index =
            (self.equalizer_preset_index + self.equalizer_presets.len() - 1)
                % self.equalizer_presets.len();
    }

    pub fn set_equalizer_preset_by_name(&mut self, name: &str) -> bool {
        if let Some(idx) = self
            .equalizer_presets
            .iter()
            .position(|p| p.name.eq_ignore_ascii_case(name))
        {
            self.equalizer_preset_index = idx;
            true
        } else {
            self.equalizer_preset_index = 0;
            false
        }
    }
}

/// Notification/alert to display
#[derive(Debug, Clone)]
pub struct Notification {
    pub message: String,
    pub is_error: bool,
    pub created_at: Instant,
    /// How long it stays on screen
    pub duration: Duration,
}

/// Cached layout rectangles from the last render, used for mouse hit-testing.
/// Automatically updated every frame, so resize and visualiser toggle are handled.
#[derive(Debug, Clone, Default)]
pub struct LayoutAreas {
    pub header: Rect,
    pub content: Rect,
    pub now_playing: Rect,
    /// Left pane for dual-pane pages (Artists tree, Playlists list)
    pub content_left: Option<Rect>,
    /// Right pane for dual-pane pages (Songs list)
    pub content_right: Option<Rect>,
}

/// Complete application state
#[derive(Debug, Default)]
pub struct AppState {
    /// Application configuration
    pub config: Config,
    /// Current page
    pub page: Page,
    /// Now playing information
    pub now_playing: NowPlaying,
    /// Play queue (songs)
    pub queue: Vec<Child>,
    /// Current position in queue
    pub queue_position: Option<usize>,
    /// Where to continue when the song that is playing was removed from the queue
    pub next_after_removed: Option<usize>,
    /// Output volume (0-100)
    pub volume: i32,
    /// Artists page state
    pub artists: ArtistsState,
    /// Queue page state
    pub queue_state: QueueState,
    /// Playlists page state
    pub playlists: PlaylistsState,
    /// Radio page state
    pub radio: RadioState,
    /// Server page state (connection settings)
    pub server_state: ServerState,
    /// Settings page state (app preferences)
    pub settings_state: SettingsState,
    /// Audio devices page state
    pub audio_devices_state: AudioDevicesState,
    /// Current notification
    pub notification: Option<Notification>,
    /// Whether the app should quit
    pub should_quit: bool,
    /// Cached layout areas from last render (for mouse hit-testing)
    pub layout: LayoutAreas,
    /// Whether currently playing a radio stream (no queue)
    pub playing_radio: bool,
    /// Last successful authenticated server ping.
    pub connected: bool,
    /// Offline library, kept separate from the playback queue.
    pub offline_songs: Vec<Child>,
    pub offline_selected: Option<usize>,
}

impl AppState {
    pub fn new(config: Config) -> Self {
        // Always use FFmpeg backend
        let audio_backend = AudioBackend::Ffmpeg;
        let mut state = Self {
            config: config.clone(),
            volume: 100,
            ..Default::default()
        };
        // Initialize server page with current values
        state.server_state.base_url = config.base_url.clone();
        state.server_state.username = config.username.clone();
        state.server_state.password = config.password.clone();
        // Initialize settings from config
        state.settings_state.audio_backend = audio_backend;
        state.settings_state.non_stop_mode = config.non_stop_mode;
        state.settings_state.equalizer_enabled = config.equalizer_enabled;
        state.settings_state.notifications_enabled = config.notifications_enabled;
        state.settings_state.show_cover_art = config.show_cover_art;
        // Initialize audio devices page: pre-select configured device
        if let Some(ref configured_device) = config.audio_output_device {
            // Pre-select the sink in the list
            if let Some(idx) = state.audio_devices_state.all_sinks
                .iter()
                .position(|s| &s.name == configured_device)
            {
                state.audio_devices_state.selected_index = idx;
                // Set filter mode based on sink type
                if state.audio_devices_state.all_sinks[idx].is_bluetooth {
                    state.audio_devices_state.mode = AudioOutputMode::Bluetooth;
                }
            }
        }
        state
    }

    /// Get the currently playing song from the queue
    pub fn current_song(&self) -> Option<&Child> {
        self.queue_position.and_then(|pos| self.queue.get(pos))
    }

    /// Show a notification
    pub fn notify(&mut self, message: impl Into<String>) {
        self.notify_for(message, false, Duration::from_secs(2));
    }

    /// Show a notification for a given time
    pub fn notify_for(&mut self, message: impl Into<String>, is_error: bool, duration: Duration) {
        self.notification = Some(Notification {
            message: message.into(),
            is_error,
            created_at: Instant::now(),
            duration,
        });
    }

    /// Keep the queue selection inside the queue
    pub fn clamp_queue_selection(&mut self) {
        self.queue_state.selected = match self.queue.len() {
            0 => None,
            len => self.queue_state.selected.map(|i| i.min(len - 1)),
        };
    }

    /// Position where "play next" inserts songs
    pub fn next_insert_position(&self) -> usize {
        self.queue_position.map(|p| p + 1).or(self.next_after_removed).unwrap_or(0).min(self.queue.len())
    }

    /// Remove a song from the queue. If it is the one playing, it keeps sounding and
    /// playback continues later with the song that followed it.
    pub fn remove_from_queue(&mut self, index: usize) -> Option<Child> {
        if index >= self.queue.len() {
            return None;
        }
        let song = self.queue.remove(index);
        if let Some(pos) = self.queue_position {
            if index < pos {
                self.queue_position = Some(pos - 1);
            } else if index == pos {
                self.queue_position = None;
                self.next_after_removed = Some(pos);
            }
        } else if let Some(next) = self.next_after_removed {
            if index < next {
                self.next_after_removed = Some(next - 1);
            }
        }
        self.clamp_queue_selection();
        Some(song)
    }

    /// Shuffle the queue, with the current song first
    pub fn shuffle_queue(&mut self) {
        use rand::seq::SliceRandom;
        let mut rng = rand::rng();
        let current = self.queue_position.filter(|&pos| pos < self.queue.len()).map(|pos| self.queue.remove(pos));
        self.queue.shuffle(&mut rng);
        if let Some(current) = current {
            self.queue.insert(0, current);
            self.queue_position = Some(0);
        } else {
            // Every song is ahead now, whatever was removed before
            self.next_after_removed = self.next_after_removed.map(|_| 0);
        }
        self.notify("Queue shuffled");
    }

    /// Correct the duration of a song once its real length is known
    pub fn correct_duration(&mut self, song_id: &str, seconds: f64) {
        let rounded = Some(seconds.round() as i32);
        for song in self.queue.iter_mut().filter(|s| s.id == song_id) {
            song.duration = rounded;
        }
        if let Some(song) = self.now_playing.song.as_mut().filter(|s| s.id == song_id) {
            song.duration = rounded;
            self.now_playing.duration = seconds;
        }
    }

    /// Show an error notification
    pub fn notify_error(&mut self, message: impl Into<String>) {
        self.notify_for(message, true, Duration::from_secs(2));
    }

    /// Check if notification should be auto-cleared
    pub fn check_notification_timeout(&mut self) {
        if let Some(ref notif) = self.notification {
            if notif.created_at.elapsed() >= notif.duration {
                self.notification = None;
            }
        }
    }

    /// Clear the notification
    pub fn clear_notification(&mut self) {
        self.notification = None;
    }
}

/// Thread-safe shared state
pub type SharedState = Arc<RwLock<AppState>>;

/// Create new shared state
pub fn new_shared_state(config: Config) -> SharedState {
    Arc::new(RwLock::new(AppState::new(config)))
}
