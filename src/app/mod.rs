//! Main application module

pub mod actions;
mod equalizer;
#[cfg(feature = "gui")]
mod engine;
mod input;
mod input_artists;
mod input_audio_devices;
mod input_equalizer;
mod input_playlists;
mod input_queue;
mod input_radio;
mod input_server;
mod input_settings;
mod mouse;
mod mouse_artists;
mod mouse_playlists;
mod library;
pub mod offline;
mod playback;
mod radio_manager;
pub mod state;

use std::io;
use std::time::Duration;

use crossterm::{
    event::{self, DisableMouseCapture, EnableMouseCapture},
    execute,
    terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
};
#[cfg(not(windows))]
use crossterm::event::{
    KeyboardEnhancementFlags, PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags,
};
use ratatui::{backend::CrosstermBackend, Terminal};
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;
use tracing::{error, info, warn};

use crate::audio::ffmpeg::FfmpegController;
use crate::audio::pipewire::PipeWireController;
use crate::config::Config;
use crate::error::{Error, UiError};
#[cfg(unix)]
use crate::mpris::server::{start_mpris_server, update_mpris_properties, MprisPlayer, MprisSnapshot};
use crate::subsonic::SubsonicClient;
use crate::ui;

pub use actions::*;
#[cfg(feature = "gui")]
pub use engine::{Collection, ConfigChange, UserAction};
pub use state::*;

/// Channel buffer size
const CHANNEL_SIZE: usize = 256;

/// Server page status while the saved connection is being checked
const SAVED_CONNECTING: &str = "Saved! Connecting...";

pub struct App {
    /// Shared application state
    state: SharedState,
    /// Subsonic client
    subsonic: Option<SubsonicClient>,
    /// FFmpeg audio controller
    ffmpeg: FfmpegController,
    /// PipeWire sample rate controller
    pipewire: PipeWireController,
    /// Channel to send audio actions
    #[allow(dead_code)]
    audio_tx: mpsc::Sender<AudioAction>,
    /// Last mouse click position and time (for second-click detection)
    last_click: Option<(u16, u16, std::time::Instant)>,
    /// Channel to receive audio actions (from MPRIS)
    audio_rx: mpsc::Receiver<AudioAction>,
    /// Last song ID used for automatic similar-song extension
    last_auto_similar_seed_id: Option<String>,
    /// Debounced equalizer apply deadline
    pending_equalizer_apply_at: Option<std::time::Instant>,
    /// Last persisted queue JSON payload (used to avoid unnecessary writes)
    last_saved_queue_json: Option<String>,
    /// Last persisted UI state JSON payload (used to avoid unnecessary writes)
    last_saved_ui_state_json: Option<String>,
    cover_key: Option<(String, String, String)>,
    cover_task: Option<tokio::task::JoinHandle<Result<image::DynamicImage, String>>>,
    cover_picker: ratatui_image::picker::Picker,
    cover_protocol: Option<ratatui_image::protocol::StatefulProtocol>,
    cache: crate::cache::SongCache,
    /// Problem found before the interface was ready, shown when it starts
    startup_error: Option<String>,
    cache_task: Option<tokio::task::JoinHandle<()>>,
    connection_task: Option<tokio::task::JoinHandle<Result<(), String>>>,
    /// None = check now
    last_connection_check: Option<std::time::Instant>,
    /// Results of background requests that continue in the main loop
    events_tx: mpsc::UnboundedSender<library::AppEvent>,
    events_rx: mpsc::UnboundedReceiver<library::AppEvent>,
    /// Number of the latest request to play something
    play_request: u64,
    /// Song whose real duration has already been looked up
    measured_song: Option<String>,
    radio_retries: u8,
    radio_retry_at: Option<std::time::Instant>,
    last_route_error: Option<String>,
    last_playback_update: std::time::Instant,
    last_persist_check: std::time::Instant,
    /// MPRIS D-Bus server (Unix / D-Bus only)
    #[cfg(unix)]
    mpris_server: Option<mpris_server::Server<MprisPlayer>>,
    /// Last state announced through MPRIS
    #[cfg(unix)]
    mpris_snapshot: Option<MprisSnapshot>,
}

#[cfg(test)]
mod cover_tests {
    use super::*;

    #[tokio::test]
    async fn disabled_covers_never_start_a_request_and_cancel_pending_work() {
        let mut config = Config::new();
        config.base_url = "http://127.0.0.1:1/".into();
        config.username = "user".into();
        config.password = "password".into();
        config.show_cover_art = false;
        let mut app = App::new(config);
        {
            let mut state = app.state.write().await;
            state.page = Page::Queue;
            state.queue.push(serde_json::from_str(r#"{"id":"song","title":"Song","coverArt":"cover"}"#).unwrap());
            state.queue_position = Some(0);
        }
        app.update_queue_cover().await;
        assert!(app.cover_key.is_none());
        assert!(app.cover_task.is_none());

        app.state.write().await.config.show_cover_art = true;
        app.update_queue_cover().await;
        assert!(app.cover_key.is_some());
        app.state.write().await.config.show_cover_art = false;
        app.update_queue_cover().await;
        assert!(app.cover_task.is_none());
        assert!(app.cover_key.is_none());
        assert!(!app.state.read().await.queue_state.cover_loading);
    }
}

/// Leave the terminal usable if the program panics
fn restore_terminal_on_panic() {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        error!("Panic: {}", panic);
        // A panic in a background thread does not close the interface
        if std::thread::current().name() == Some("main") {
            let _ = disable_raw_mode();
            #[cfg(not(windows))]
            let _ = execute!(io::stdout(), PopKeyboardEnhancementFlags);
            let _ = execute!(io::stdout(), LeaveAlternateScreen, DisableMouseCapture, crossterm::cursor::Show);
            default_hook(panic);
        }
    }));
}

#[cfg(test)]
mod playback_tests {
    use super::*;
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

    fn song(id: &str) -> crate::subsonic::models::Child {
        serde_json::from_str(&format!(r#"{{"id":"{id}","title":"{id}"}}"#)).unwrap()
    }

    /// App with a server that does not answer and no sound card
    async fn app_with_queue(ids: &[&str]) -> App {
        let mut config = Config::new();
        config.base_url = "http://127.0.0.1:1/".into();
        config.username = "user".into();
        config.password = "password".into();
        config.cache_size_gb = 0;
        let app = App::new(config);
        {
            let mut state = app.state.write().await;
            state.page = Page::Queue;
            state.connected = true;
            state.queue = ids.iter().map(|id| song(id)).collect();
        }
        app
    }

    async fn press(app: &mut App, c: char) {
        app.handle_key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)).await.unwrap();
    }

    #[tokio::test]
    async fn moving_songs_after_the_queue_shrinks_does_not_panic() {
        let mut app = app_with_queue(&["a", "b"]).await;
        app.state.write().await.queue_state.selected = Some(9);
        press(&mut app, 'K').await;
        assert_eq!(app.state.read().await.queue[0].id, "b");
        press(&mut app, 'C').await;
        press(&mut app, 'J').await;
        press(&mut app, 'K').await;
        assert!(app.state.read().await.queue.is_empty());
    }

    #[tokio::test]
    async fn removing_the_current_song_continues_with_the_following_one() {
        let mut app = app_with_queue(&["a", "b", "c", "d"]).await;
        {
            let mut state = app.state.write().await;
            state.queue_position = Some(2);
            state.queue_state.selected = Some(2);
        }
        press(&mut app, 'd').await;
        app.state.write().await.queue_state.selected = Some(0);
        press(&mut app, 'd').await;
        app.next_track().await.unwrap();
        let state = app.state.read().await;
        assert_eq!(state.now_playing.song.as_ref().unwrap().id, "d");
    }

    #[tokio::test]
    async fn a_song_replaces_the_radio_and_a_failure_is_not_shown_as_playing() {
        let mut app = app_with_queue(&["a"]).await;
        app.state.write().await.playing_radio = true;
        app.play_queue_position(0).await.unwrap();
        let state = app.state.read().await;
        assert!(!state.playing_radio);
        assert_eq!(state.now_playing.state, PlaybackState::Stopped);
        assert!(state.notification.as_ref().unwrap().is_error);
    }

    #[tokio::test]
    async fn repeat_starts_the_queue_again() {
        let mut app = app_with_queue(&["a", "b"]).await;
        app.state.write().await.queue_position = Some(1);
        app.next_track().await.unwrap();
        assert_eq!(app.state.read().await.queue_position, Some(1));
        app.state.write().await.config.repeat_queue = true;
        app.next_track().await.unwrap();
        assert_eq!(app.state.read().await.queue_position, Some(0));
    }

    #[tokio::test]
    async fn offline_queue_without_cached_songs_stops() {
        let mut app = app_with_queue(&["a", "b"]).await;
        {
            let mut state = app.state.write().await;
            state.connected = false;
            state.queue_position = Some(0);
            state.now_playing.state = PlaybackState::Playing;
        }
        app.next_track().await.unwrap();
        assert_eq!(app.state.read().await.now_playing.state, PlaybackState::Stopped);
    }

    #[test]
    fn real_duration_replaces_the_estimate() {
        let mut state = AppState { queue: vec![song("a"), song("b")], ..Default::default() };
        state.queue[0].duration = Some(1402);
        state.now_playing.song = Some(state.queue[0].clone());
        state.correct_duration("a", 227.3);
        assert_eq!(state.queue[0].duration, Some(227));
        assert_eq!(state.queue[1].duration, None);
        assert_eq!(state.now_playing.duration, 227.3);
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct QueueSnapshot {
    queue: Vec<crate::subsonic::models::Child>,
    queue_position: Option<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct UiStateSnapshot {
    page_index: usize,
    artists_selected_index: Option<usize>,
    artists_selected_song: Option<usize>,
    artists_focus: usize,
    artists_tree_scroll_offset: usize,
    artists_song_scroll_offset: usize,
    artists_expanded: Vec<String>,
    queue_selected: Option<usize>,
    queue_scroll_offset: usize,
    #[serde(default)]
    queue_min_playback_rating: u8,
    playlists_selected_playlist: Option<usize>,
    playlists_selected_song: Option<usize>,
    playlists_focus: usize,
    playlists_playlist_scroll_offset: usize,
    playlists_song_scroll_offset: usize,
    radio_selected: Option<usize>,
    radio_scroll_offset: usize,
}

impl App {
    /// Create a new application instance
    pub fn new(config: Config) -> Self {
        let (audio_tx, audio_rx) = mpsc::channel(CHANNEL_SIZE);
        let (events_tx, events_rx) = mpsc::unbounded_channel();

        let state = new_shared_state(config.clone());

        let subsonic = if config.is_configured() {
            match SubsonicClient::new(&config.base_url, &config.username, &config.password) {
                Ok(client) => Some(client),
                Err(e) => {
                    warn!("Failed to create Subsonic client: {}", e);
                    None
                }
            }
        } else {
            None
        };

        // Apply saved audio sink so CPAL streams go to the right device from startup
        #[cfg(target_os = "linux")]
        if let Some(ref sink) = config.audio_output_device {
            crate::audio::set_stream_target(Some(sink));
        }

        Self {
            state,
            subsonic,
            ffmpeg: FfmpegController::with_device(config.audio_output_device.clone()),
            pipewire: PipeWireController::new(),
            audio_tx,
            last_click: None,
            audio_rx,
            last_auto_similar_seed_id: None,
            pending_equalizer_apply_at: None,
            last_saved_queue_json: None,
            last_saved_ui_state_json: None,
            cover_key: None,
            cover_task: None,
            cover_picker: ratatui_image::picker::Picker::halfblocks(),
            cover_protocol: None,
            cache: crate::cache::SongCache::default(),
            startup_error: None,
            cache_task: None,
            connection_task: None,
            last_connection_check: None,
            events_tx,
            events_rx,
            play_request: 0,
            measured_song: None,
            radio_retries: 0,
            radio_retry_at: None,
            last_route_error: None,
            last_playback_update: std::time::Instant::now(),
            last_persist_check: std::time::Instant::now(),
            #[cfg(unix)]
            mpris_server: None,
            #[cfg(unix)]
            mpris_snapshot: None,
        }
    }

    /// Show a message as soon as the interface starts
    pub fn set_startup_error(&mut self, message: Option<String>) {
        self.startup_error = message;
    }

    pub fn shared_state(&self) -> SharedState {
        self.state.clone()
    }

    /// Leave in order when the terminal window is closed or the process is terminated,
    /// so that the system's sample rate is restored.
    #[cfg(unix)]
    fn quit_on_signals(&self) {
        use tokio::signal::unix::{signal, SignalKind};
        let kinds = [SignalKind::hangup(), SignalKind::terminate(), SignalKind::interrupt()];
        for kind in kinds {
            let Ok(mut stream) = signal(kind) else { continue };
            let shared = self.state.clone();
            tokio::spawn(async move {
                stream.recv().await;
                info!("Signal received, quitting");
                shared.write().await.should_quit = true;
                // Without a terminal the main loop may never come back
                tokio::time::sleep(Duration::from_secs(2)).await;
                warn!("The interface did not close in time, exiting");
                let _ = PipeWireController::new().restore_original();
                std::process::exit(1);
            });
        }
    }

    /// Prepare everything that does not depend on the interface: audio, media keys and presets
    async fn start(&mut self) {
        // Undo the sample rate left behind if the previous run was killed
        if let Err(e) = self.pipewire.restore_original() {
            warn!("Could not restore the sample rate: {}", e);
        }
        self.cache.trim(self.state.read().await.config.cache_size_gb).await;
        // Initialize FFmpeg backend (only supported backend)
        if FfmpegController::check_available() {
            if let Err(e) = self.ffmpeg.start() {
                let mut state = self.state.write().await;
                state.notify_error(format!("Failed to start FFmpeg: {}. Playback won't work.", e));
                drop(state);
                warn!("Failed to start FFmpeg: {} - audio playback won't work", e);
            } else {
                info!("FFmpeg audio backend started successfully");
            }
        } else {
            let mut state = self.state.write().await;
            state.notify_error("FFmpeg not found. Install FFmpeg for audio playback.");
            drop(state);
            warn!("FFmpeg not found");
        }

        // Start MPRIS server for media key support (Unix / D-Bus only)
        #[cfg(unix)]
        match start_mpris_server(self.state.clone(), self.audio_tx.clone()).await {
            Ok(server) => {
                info!("MPRIS server started");
                self.mpris_server = Some(server);
            }
            Err(e) => {
                warn!("Failed to start MPRIS server: {} — media keys won't work", e);
            }
        }

        // Seed and load themes
        {
            use crate::ui::theme::{load_themes, seed_default_themes};
            if let Some(themes_dir) = crate::config::paths::themes_dir() {
                seed_default_themes(&themes_dir);
            }
            let themes = load_themes();
            let mut state = self.state.write().await;
            let theme_name = state.config.theme.clone();
            state.settings_state.themes = themes;
            state.settings_state.set_theme_by_name(&theme_name);
        }

        // Seed and load equalizer presets from JSON files
        {
            use crate::config::equalizer::{load_presets, seed_default_presets};
            seed_default_presets();
            let presets = load_presets();
            let mut state = self.state.write().await;
            let selected = state.config.equalizer_preset.clone();
            state.settings_state.equalizer_presets = presets;
            state.settings_state.set_equalizer_preset_by_name(&selected);
        }

        // Apply equalizer selection to the selected audio backend.
        self.apply_equalizer_from_state().await;

        #[cfg(unix)]
        self.quit_on_signals();
    }

    /// Run the application in the terminal
    pub async fn run(&mut self) -> Result<(), Error> {
        self.start().await;

        // Setup terminal
        restore_terminal_on_panic();
        enable_raw_mode().map_err(UiError::TerminalInit)?;
        let mut stdout = io::stdout();
        #[cfg(not(windows))]
        execute!(
            stdout,
            EnterAlternateScreen,
            EnableMouseCapture,
            PushKeyboardEnhancementFlags(
                KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES
                    | KeyboardEnhancementFlags::REPORT_EVENT_TYPES
            )
        )
            .map_err(UiError::TerminalInit)?;
        #[cfg(windows)]
        execute!(stdout, EnterAlternateScreen, EnableMouseCapture)
            .map_err(UiError::TerminalInit)?;
        let backend = CrosstermBackend::new(stdout);
        let mut terminal = Terminal::new(backend).map_err(UiError::TerminalInit)?;

        self.cover_picker = ratatui_image::picker::Picker::from_query_stdio()
            .unwrap_or_else(|e| {
                warn!("Image protocol detection failed: {}", e);
                ratatui_image::picker::Picker::halfblocks()
            });
        info!("Cover art protocol: {:?}", self.cover_picker.protocol_type());

        info!("Terminal initialized");

        self.load_session().await;

        // Main event loop
        let result = self.event_loop(&mut terminal).await;

        self.close().await;

        // Cleanup terminal
        disable_raw_mode().map_err(UiError::TerminalInit)?;
        #[cfg(not(windows))]
        execute!(
            terminal.backend_mut(),
            LeaveAlternateScreen,
            DisableMouseCapture,
            PopKeyboardEnhancementFlags
        )
            .map_err(UiError::TerminalInit)?;
        #[cfg(windows)]
        execute!(terminal.backend_mut(), LeaveAlternateScreen, DisableMouseCapture)
            .map_err(UiError::TerminalInit)?;
        terminal.show_cursor().map_err(UiError::Render)?;

        info!("Terminal restored");
        result
    }

    /// Connect to the server and restore the previous session
    async fn load_session(&mut self) {
        // Load initial data if configured
        if let Some(client) = self.subsonic.as_ref() {
            match tokio::time::timeout(Duration::from_secs(2), client.ping()).await {
                Ok(Ok(())) => {
                    self.state.write().await.connected = true;
                    let load = library::load_library(client, &self.state);
                    if tokio::time::timeout(Duration::from_secs(3), load).await.is_err() {
                        // Large library or slow network: start now and finish in the background
                        self.state.write().await.notify_for("Loading library...", false, Duration::from_secs(10));
                        self.spawn_library_load(true);
                    }
                },
                _ => warn!("Server unavailable at startup; restoring local state"),
            }
        }

        // Restore persisted queue from previous session
        self.load_persisted_queue().await;
        self.load_persisted_ui_state().await;
        {
            let mut state = self.state.write().await;
            if !state.connected {
                state.offline_songs = crate::cache::SongCache::songs(&state.config);
                state.offline_selected = (!state.offline_songs.is_empty()).then_some(0);
                if !state.offline_songs.is_empty() { state.page = Page::Artists; }
            }
        }

        if let Some(message) = self.startup_error.take() {
            self.state.write().await.notify_for(message, true, Duration::from_secs(15));
        }
    }

    /// Save the session and stop the audio
    async fn close(&mut self) {
        // Persist queue snapshot one last time before shutdown
        self.maybe_persist_queue().await;
        self.maybe_persist_ui_state().await;

        // Cleanup audio backends
        if let Some(task) = self.cache_task.take() { task.abort(); }
        if let Some(task) = self.connection_task.take() { task.abort(); }
        let _ = self.ffmpeg.quit();
    }

    async fn load_persisted_queue(&mut self) {
        let Some(path) = crate::config::paths::queue_file() else {
            return;
        };

        if !path.exists() {
            return;
        }

        let contents = match std::fs::read_to_string(&path) {
            Ok(c) => c,
            Err(e) => {
                warn!("Failed to read queue snapshot '{}': {}", path.display(), e);
                return;
            }
        };

        let snapshot: QueueSnapshot = match serde_json::from_str(&contents) {
            Ok(s) => s,
            Err(e) => {
                warn!("Failed to parse queue snapshot '{}': {}", path.display(), e);
                return;
            }
        };

        let mut state = self.state.write().await;
        state.queue = snapshot.queue;
        state.queue_position = snapshot
            .queue_position
            .filter(|&pos| pos < state.queue.len());
        state.queue_state.selected = if state.queue.is_empty() {
            None
        } else {
            state.queue_position.or(Some(0))
        };

        info!("Restored persisted queue with {} songs", state.queue.len());

        if let Ok(json) = serde_json::to_string(&QueueSnapshot {
            queue: state.queue.clone(),
            queue_position: state.queue_position,
        }) {
            self.last_saved_queue_json = Some(json);
        }
    }

    async fn maybe_persist_queue(&mut self) {
        let snapshot = {
            let state = self.state.read().await;
            QueueSnapshot {
                queue: state.queue.clone(),
                queue_position: state.queue_position,
            }
        };

        let json = match serde_json::to_string(&snapshot) {
            Ok(j) => j,
            Err(e) => {
                warn!("Failed to serialize queue snapshot: {}", e);
                return;
            }
        };

        if self.last_saved_queue_json.as_deref() == Some(json.as_str()) {
            return;
        }

        let Some(path) = crate::config::paths::queue_file() else {
            return;
        };

        if let Some(parent) = path.parent() {
            if let Err(e) = std::fs::create_dir_all(parent) {
                warn!("Failed to create queue snapshot directory '{}': {}", parent.display(), e);
                return;
            }
        }

        if let Err(e) = std::fs::write(&path, &json) {
            warn!("Failed to persist queue snapshot '{}': {}", path.display(), e);
            return;
        }

        self.last_saved_queue_json = Some(json);
    }

    fn build_ui_snapshot(state: &AppState) -> UiStateSnapshot {
        let mut artists_expanded: Vec<String> = state.artists.expanded.iter().cloned().collect();
        artists_expanded.sort();

        UiStateSnapshot {
            page_index: state.page.index(),
            artists_selected_index: state.artists.selected_index,
            artists_selected_song: state.artists.selected_song,
            artists_focus: state.artists.focus,
            artists_tree_scroll_offset: state.artists.tree_scroll_offset,
            artists_song_scroll_offset: state.artists.song_scroll_offset,
            artists_expanded,
            queue_selected: state.queue_state.selected,
            queue_scroll_offset: state.queue_state.scroll_offset,
            queue_min_playback_rating: state.queue_state.min_playback_rating.min(5),
            playlists_selected_playlist: state.playlists.selected_playlist,
            playlists_selected_song: state.playlists.selected_song,
            playlists_focus: state.playlists.focus,
            playlists_playlist_scroll_offset: state.playlists.playlist_scroll_offset,
            playlists_song_scroll_offset: state.playlists.song_scroll_offset,
            radio_selected: state.radio.selected,
            radio_scroll_offset: state.radio.scroll_offset,
        }
    }

    async fn load_persisted_ui_state(&mut self) {
        let Some(path) = crate::config::paths::ui_state_file() else {
            return;
        };

        if !path.exists() {
            return;
        }

        let contents = match std::fs::read_to_string(&path) {
            Ok(c) => c,
            Err(e) => {
                warn!("Failed to read UI snapshot '{}': {}", path.display(), e);
                return;
            }
        };

        let snapshot: UiStateSnapshot = match serde_json::from_str(&contents) {
            Ok(s) => s,
            Err(e) => {
                warn!("Failed to parse UI snapshot '{}': {}", path.display(), e);
                return;
            }
        };

        let mut state = self.state.write().await;

        state.page = Page::from_index(snapshot.page_index);

        state.artists.expanded = snapshot.artists_expanded.into_iter().collect();
        state.artists.focus = snapshot.artists_focus.min(1);
        state.artists.tree_scroll_offset = snapshot.artists_tree_scroll_offset;
        state.artists.song_scroll_offset = snapshot.artists_song_scroll_offset;
        let artist_tree_len = crate::ui::pages::artists::build_tree_items(&state).len();
        state.artists.selected_index = snapshot
            .artists_selected_index
            .filter(|&idx| idx < artist_tree_len);
        state.artists.selected_song = snapshot
            .artists_selected_song
            .filter(|&idx| idx < state.artists.songs.len());

        state.queue_state.selected = snapshot.queue_selected.filter(|&idx| idx < state.queue.len());
        state.queue_state.scroll_offset = snapshot.queue_scroll_offset;
        state.queue_state.min_playback_rating = snapshot.queue_min_playback_rating.min(5);

        state.playlists.selected_playlist = snapshot
            .playlists_selected_playlist
            .filter(|&idx| idx < state.playlists.playlists.len());
        state.playlists.selected_song = snapshot
            .playlists_selected_song
            .filter(|&idx| idx < state.playlists.songs.len());
        state.playlists.focus = snapshot.playlists_focus.min(1);
        state.playlists.playlist_scroll_offset = snapshot.playlists_playlist_scroll_offset;
        state.playlists.song_scroll_offset = snapshot.playlists_song_scroll_offset;

        state.radio.selected = snapshot.radio_selected.filter(|&idx| idx < state.radio.stations.len());
        state.radio.scroll_offset = snapshot.radio_scroll_offset;

        info!("Restored UI state (page: {})", state.page.label());

        if let Ok(json) = serde_json::to_string(&Self::build_ui_snapshot(&state)) {
            self.last_saved_ui_state_json = Some(json);
        }
    }

    async fn maybe_persist_ui_state(&mut self) {
        let json = {
            let state = self.state.read().await;
            match serde_json::to_string(&Self::build_ui_snapshot(&state)) {
                Ok(j) => j,
                Err(e) => {
                    warn!("Failed to serialize UI snapshot: {}", e);
                    return;
                }
            }
        };

        if self.last_saved_ui_state_json.as_deref() == Some(json.as_str()) {
            return;
        }

        let Some(path) = crate::config::paths::ui_state_file() else {
            return;
        };

        if let Some(parent) = path.parent() {
            if let Err(e) = std::fs::create_dir_all(parent) {
                warn!("Failed to create UI snapshot directory '{}': {}", parent.display(), e);
                return;
            }
        }

        if let Err(e) = std::fs::write(&path, &json) {
            warn!("Failed to persist UI snapshot '{}': {}", path.display(), e);
            return;
        }

        self.last_saved_ui_state_json = Some(json);
    }

    async fn set_song_rating_and_sync(
        &mut self,
        song_id: String,
        rating: u8,
        title: String,
    ) -> Result<(), Error> {
        if rating > 5 {
            let mut state = self.state.write().await;
            state.notify_error("Rating must be between 0 and 5");
            return Ok(());
        }

        if let Some(ref client) = self.subsonic {
            match client.set_rating(&song_id, rating).await {
                Ok(()) => {
                    let mut state = self.state.write().await;
                    Self::sync_song_rating_in_state(&mut state, &song_id, rating);
                    state.notify(format!("Rating: {}/5 - {}", rating, title));
                }
                Err(e) => {
                    let mut state = self.state.write().await;
                    state.notify_error(format!("Failed to set rating: {}", e));
                }
            }
        } else {
            let mut state = self.state.write().await;
            state.notify_error("Server not configured");
        }

        Ok(())
    }

    fn sync_song_rating_in_state(state: &mut AppState, song_id: &str, rating: u8) {
        let new_rating = if rating == 0 { None } else { Some(rating) };

        for song in &mut state.artists.songs {
            if song.id == song_id {
                song.user_rating = new_rating;
            }
        }

        for song in &mut state.queue {
            if song.id == song_id {
                song.user_rating = new_rating;
            }
        }

        if let Some(song) = &mut state.now_playing.song {
            if song.id == song_id {
                song.user_rating = new_rating;
            }
        }
    }

    /// Main event loop
    async fn update_queue_cover(&mut self) {
        let key = {
            let state = self.state.read().await;
            if state.config.show_cover_art && state.page == Page::Queue && !state.playing_radio {
                state.current_song().and_then(|song| song.cover_art.as_ref())
                    .filter(|id| !id.is_empty())
                    .map(|id| (state.config.base_url.clone(), state.config.username.clone(), id.clone()))
            } else {
                None
            }
        };
        if key != self.cover_key {
            if let Some(task) = self.cover_task.take() { task.abort(); }
            self.cover_key = key.clone();
            self.cover_protocol = None;
            let mut state = self.state.write().await;
            state.queue_state.cover_loading = false;
            if let (Some((_, _, id)), Some(client)) = (key, self.subsonic.clone()) {
                state.queue_state.cover_loading = true;
                self.cover_task = Some(tokio::spawn(async move {
                    let bytes = client.get_cover_art(&id).await.map_err(|e| e.to_string())?;
                    tokio::task::spawn_blocking(move || {
                        let reader = image::ImageReader::new(std::io::Cursor::new(bytes))
                            .with_guessed_format().map_err(|e| e.to_string())?;
                        let mut limits = image::Limits::default();
                        limits.max_image_width = Some(4096);
                        limits.max_image_height = Some(4096);
                        let mut reader = reader;
                        reader.limits(limits);
                        reader.decode().map_err(|e| e.to_string())
                    }).await.map_err(|e| e.to_string())?
                }));
            }
        }
        if self.cover_task.as_ref().is_some_and(|task| task.is_finished()) {
            if let Some(task) = self.cover_task.take() {
                let result = task.await;
                let mut state = self.state.write().await;
                state.queue_state.cover_loading = false;
                match result {
                    Ok(Ok(image)) => {
                        self.cover_protocol = Some(self.cover_picker.new_resize_protocol(image));
                    }
                    Ok(Err(e)) => warn!("Could not load cover art: {}", e),
                    Err(e) => warn!("Cover art task failed: {}", e),
                }
            }
        }
    }

    async fn event_loop(
        &mut self,
        terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    ) -> Result<(), Error> {
        loop {
            self.update_queue_cover().await;
            let tick_rate = self.tick_rate();

            // Draw UI
            {
                let mut state = self.state.write().await;
                terminal
                    .draw(|frame| ui::draw(frame, &mut state, self.cover_protocol.as_mut()))
                    .map_err(UiError::Render)?;
            }

            // Check for quit
            {
                let state = self.state.read().await;
                if state.should_quit {
                    break;
                }
            }

            // Handle events with timeout
            if event::poll(tick_rate).map_err(UiError::Input)? {
                let event = event::read().map_err(UiError::Input)?;
                self.handle_event(event).await?;
            }

            self.tick().await;
        }

        Ok(())
    }

    /// Time between ticks. While a track loads, check often so that it starts right away.
    fn tick_rate(&self) -> Duration {
        Duration::from_millis(if self.ffmpeg.is_loading() { 20 } else { 100 })
    }

    /// One step of the player, common to every interface
    async fn tick(&mut self) {
        self.update_connection().await;
        self.handle_app_events().await;
        self.poll_audio().await;

        // Process any pending audio actions (from MPRIS)
        while let Ok(action) = self.audio_rx.try_recv() {
            match action {
                AudioAction::TogglePause => { let _ = self.toggle_pause().await; }
                AudioAction::Pause => { let _ = self.pause_playback().await; }
                AudioAction::Resume => { let _ = self.resume_playback().await; }
                AudioAction::Next => { let _ = self.next_track().await; }
                AudioAction::Previous => { let _ = self.prev_track().await; }
                AudioAction::Stop => { let _ = self.stop_playback().await; }
                AudioAction::Seek(pos) => {
                    if let Err(e) = self.audio_seek(pos) {
                        warn!("MPRIS seek failed: {}", e);
                    } else {
                        let mut state = self.state.write().await;
                        state.now_playing.position = pos;
                    }
                }
                AudioAction::SeekRelative(offset) => {
                    let _ = self.audio_seek_relative(offset);
                }
                AudioAction::SetVolume(vol) => {
                    let _ = self.audio_set_volume(vol);
                    self.state.write().await.volume = vol.clamp(0, 100);
                }
            }
        }

        // Apply pending equalizer change after debounce window.
        self.maybe_apply_scheduled_equalizer().await;

        // Update playback position every ~500ms
        let now = std::time::Instant::now();
        // and right away when a track ends, so that the next one follows it closely
        if now.duration_since(self.last_playback_update) >= Duration::from_millis(500) || self.ffmpeg.is_drained() {
            self.last_playback_update = now;
            self.update_playback_info().await;
            #[cfg(unix)]
            if let Some(ref server) = self.mpris_server {
                if let Err(e) = update_mpris_properties(server, &self.state, &mut self.mpris_snapshot).await {
                    tracing::debug!("Failed to update MPRIS properties: {}", e);
                }
            }
        }

        // Check for notification auto-clear (after 2 seconds)
        {
            let mut state = self.state.write().await;
            state.check_notification_timeout();
        }

        // Persist queue snapshot every second if it changed
        if self.last_persist_check.elapsed() >= Duration::from_secs(1) {
            self.last_persist_check = std::time::Instant::now();
            self.maybe_persist_queue().await;
            self.maybe_persist_ui_state().await;
        }
    }

    async fn update_connection(&mut self) {
        if self.connection_task.as_ref().is_some_and(|t| t.is_finished()) {
            if let Some(task) = self.connection_task.take() {
                let result = task.await.unwrap_or_else(|e| Err(e.to_string()));
                let connected = result.is_ok();
                let was_connected = {
                    let mut state = self.state.write().await;
                    let previous = state.connected;
                    state.connected = connected;
                    if state.server_state.status.as_deref() == Some(SAVED_CONNECTING) {
                        state.server_state.status = Some(match &result {
                            Ok(()) => "Connected".to_string(),
                            Err(e) => format!("Saved, but the connection failed: {}", e),
                        });
                    }
                    if !connected && previous {
                        state.offline_songs = crate::cache::SongCache::songs(&state.config);
                        state.offline_selected = (!state.offline_songs.is_empty()).then_some(0);
                    }
                    previous
                };
                if connected && !was_connected {
                    self.spawn_library_load(false);
                }
            }
        }
        if self.connection_task.is_none() && self.last_connection_check.is_none_or(|t| t.elapsed() >= Duration::from_secs(10)) {
            self.last_connection_check = Some(std::time::Instant::now());
            if let Some(client) = self.subsonic.clone() {
                self.connection_task = Some(tokio::spawn(async move {
                    match tokio::time::timeout(Duration::from_secs(3), client.ping()).await {
                        Ok(result) => result.map_err(|e| e.to_string()),
                        Err(_) => Err("the server does not respond".to_string()),
                    }
                }));
            } else { self.state.write().await.connected = false; }
        }
    }

    async fn cache_songs(&mut self, songs: Vec<crate::subsonic::models::Child>, manual: bool) {
        if self.cache_task.as_ref().is_some_and(|t| !t.is_finished()) {
            if manual { self.state.write().await.notify_error("A cache download is already running"); }
            return;
        }
        let config = self.state.read().await.config.clone();
        if config.cache_size_gb == 0 {
            if manual { self.state.write().await.notify_error("Cache is disabled in Settings"); }
            return;
        }
        let Some(client) = self.subsonic.clone() else { return };
        let cache = self.cache.clone();
        let state = self.state.clone();
        if manual { state.write().await.notify(format!("Caching {} song(s)...", songs.len())); }
        self.cache_task = Some(tokio::spawn(async move {
            let mut failures = 0;
            for song in songs {
                let Ok(url) = client.get_stream_url(&song.id) else { failures += 1; continue };
                if let Err(e) = cache.download(config.clone(), song, url).await {
                    warn!("Song cache download failed: {}", e); failures += 1;
                }
            }
            if manual {
                let mut state = state.write().await;
                if failures == 0 { state.notify("Cache download complete"); }
                else { state.notify_error(format!("Cache download: {} song(s) failed", failures)); }
            }
        }));
    }
}
