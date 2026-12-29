//! The player without a terminal: receives orders from the graphical interface.

use std::sync::Arc;

use tokio::sync::mpsc::UnboundedReceiver;

use crate::audio::tap::SampleTap;
use crate::config::equalizer::{save_preset, EqualizerPreset};
use crate::subsonic::models::InternetRadioStation;

use super::*;

/// Preset where the changes made with the sliders are kept, so that the others stay intact
const CUSTOM_PRESET: &str = "Custom";

/// What the user can do in the graphical interface
#[derive(Debug, Clone)]
pub enum UserAction {
    /// Resume, restart or start the queue, like the Winamp play button
    Play,
    TogglePause,
    /// Pause, or do the same as the play button
    PlayPause,
    /// Stop and keep the queue
    Stop,
    Next,
    Previous,
    Seek(f64),
    SetVolume(i32),
    SetBalance(f32),
    PlayPosition(usize),
    /// Positions to remove, in any order
    RemoveFromQueue(Vec<usize>),
    ShuffleQueue,
    SetEqualizerEnabled(bool),
    SetEqualizerPreset(usize),
    SetEqualizerBand { band: usize, gain: f32 },
    SetPreamp(f32),
    /// The slider was released: save the changes
    SaveEqualizer,
    LoadAlbums { artist_id: String, name: String },
    OpenCollection { collection: Collection, name: String, play: bool },
    PlayRadio(InternetRadioStation),
    /// Search stations in Radio Browser; empty filters give the most popular ones
    SearchRadio { name: String, country: String, genre: String },
    /// Save a station found in Radio Browser to the server
    AddRadio(InternetRadioStation),
    RefreshLibrary,
    SaveServer { base_url: String, username: String, password: String },
    SetAudioOutput(Option<String>),
    /// Change a preference and save it
    ChangeConfig(ConfigChange),
}

#[derive(Debug, Clone)]
pub enum Collection {
    Artist(String),
    Album(String),
    Playlist(String),
}

#[derive(Debug, Clone)]
pub enum ConfigChange {
    Repeat(bool),
    NonStop(bool),
    Notifications(bool),
    Skin(String),
    Scale(u8),
    Unit(f32),
    Classic(bool),
    WindowSize(u32, u32),
    RadioBrowser(bool),
    ShowEqualizer(bool),
    ShowPlaylist(bool),
    PlaylistHeight(u32),
}

impl App {
    pub fn sample_tap(&self) -> Arc<SampleTap> {
        self.ffmpeg.sample_tap()
    }

    /// Run the player until the interface closes the channel or something asks to quit.
    /// `changed` is called after every step.
    pub async fn run_engine(mut self, mut actions: UnboundedReceiver<UserAction>, changed: impl Fn()) {
        self.start().await;
        self.load_session().await;
        loop {
            match tokio::time::timeout(self.tick_rate(), actions.recv()).await {
                Ok(Some(action)) => {
                    self.handle_action(action).await;
                    while let Ok(action) = actions.try_recv() {
                        self.handle_action(action).await;
                    }
                }
                Ok(None) => break,
                Err(_) => {}
            }
            self.tick().await;
            changed();
            if self.state.read().await.should_quit { break; }
        }
        self.close().await;
        self.state.write().await.should_quit = true;
        changed();
    }

    async fn handle_action(&mut self, action: UserAction) {
        match action {
            UserAction::Play => self.play_button().await,
            UserAction::PlayPause => {
                let playing = self.state.read().await.now_playing.state == PlaybackState::Playing;
                if playing { let _ = self.toggle_pause().await; } else { self.play_button().await; }
            }
            UserAction::TogglePause => { let _ = self.toggle_pause().await; }
            UserAction::Stop => {
                self.play_request += 1;
                self.radio_retry_at = None;
                self.stop_at_end(None).await;
                let mut state = self.state.write().await;
                if state.playing_radio {
                    state.playing_radio = false;
                    state.now_playing.song = None;
                }
            }
            UserAction::Next => { let _ = self.next_track().await; }
            UserAction::Previous => { let _ = self.prev_track().await; }
            UserAction::Seek(position) => {
                if self.state.read().await.playing_radio { return; }
                match self.audio_seek(position) {
                    Ok(()) => self.state.write().await.now_playing.position = position,
                    Err(e) => warn!("Seek failed: {}", e),
                }
            }
            UserAction::SetVolume(volume) => {
                let _ = self.audio_set_volume(volume);
                self.state.write().await.volume = volume.clamp(0, 100);
            }
            UserAction::SetBalance(balance) => self.ffmpeg.set_balance(balance),
            UserAction::PlayPosition(position) => { let _ = self.play_queue_position(position).await; }
            UserAction::RemoveFromQueue(mut positions) => {
                positions.sort_unstable();
                positions.dedup();
                let mut state = self.state.write().await;
                for position in positions.into_iter().rev() {
                    state.remove_from_queue(position);
                }
            }
            UserAction::ShuffleQueue => self.state.write().await.shuffle_queue(),
            UserAction::SetEqualizerEnabled(enabled) => {
                self.state.write().await.settings_state.equalizer_enabled = enabled;
                self.equalizer_changed(true).await;
            }
            UserAction::SetEqualizerPreset(index) => {
                {
                    let mut state = self.state.write().await;
                    if index >= state.settings_state.equalizer_presets.len() { return; }
                    state.settings_state.equalizer_preset_index = index;
                }
                self.equalizer_changed(true).await;
            }
            UserAction::SetEqualizerBand { band, gain } => {
                self.state.write().await.settings_state.set_custom_band(band, gain);
                self.equalizer_changed(false).await;
            }
            UserAction::SetPreamp(gain) => {
                self.state.write().await.config.equalizer_preamp = gain.clamp(-20.0, 20.0);
                self.equalizer_changed(false).await;
            }
            UserAction::SaveEqualizer => {
                let preset = self.state.read().await.settings_state.current_equalizer_preset().clone();
                if preset.name == CUSTOM_PRESET {
                    if let Err(e) = save_preset(&preset) {
                        self.state.write().await.notify_error(format!("Failed to save preset: {}", e));
                    }
                }
                self.save_equalizer_config().await;
            }
            UserAction::LoadAlbums { artist_id, name } => self.expand_artist(artist_id, name),
            UserAction::OpenCollection { collection, name, play } => self.open_collection(collection, name, play),
            UserAction::PlayRadio(station) => { let _ = self.play_radio_station(&station).await; }
            UserAction::SearchRadio { name, country, genre } => {
                {
                    let mut state = self.state.write().await;
                    (state.radio.browser_query, state.radio.browser_country, state.radio.browser_genre) = (name, country, genre);
                }
                self.search_radio_browser().await;
            }
            UserAction::AddRadio(station) => self.add_browser_station(&station).await,
            UserAction::RefreshLibrary => self.spawn_library_load(true),
            UserAction::SaveServer { base_url, username, password } => {
                {
                    let mut state = self.state.write().await;
                    state.server_state.base_url = base_url;
                    state.server_state.username = username;
                    state.server_state.password = password;
                }
                self.save_server().await;
            }
            UserAction::SetAudioOutput(sink) => self.apply_audio_sink(sink).await,
            UserAction::ChangeConfig(change) => {
                let mut state = self.state.write().await;
                match change {
                    ConfigChange::Repeat(on) => state.config.repeat_queue = on,
                    ConfigChange::NonStop(on) => {
                        state.config.non_stop_mode = on;
                        state.settings_state.non_stop_mode = on;
                    }
                    ConfigChange::Notifications(on) => {
                        state.config.notifications_enabled = on;
                        state.settings_state.notifications_enabled = on;
                    }
                    ConfigChange::Skin(name) => state.config.gui_skin = name,
                    ConfigChange::Scale(scale) => state.config.gui_scale = scale,
                    ConfigChange::Unit(unit) => state.config.gui_unit = unit,
                    ConfigChange::RadioBrowser(on) => state.config.radio_browser_enabled = on,
                    ConfigChange::Classic(on) => state.config.gui_classic = on,
                    ConfigChange::WindowSize(width, height) => (state.config.gui_width, state.config.gui_height) = (width, height),
                    ConfigChange::ShowEqualizer(on) => state.config.gui_show_equalizer = on,
                    ConfigChange::ShowPlaylist(on) => state.config.gui_show_playlist = on,
                    ConfigChange::PlaylistHeight(height) => state.config.gui_playlist_height = height,
                }
                if let Err(e) = state.config.save() {
                    state.notify_error(format!("Failed to save: {}", e));
                }
            }
        }
    }

    async fn play_button(&mut self) {
        let (playback, position, radio) = {
            let state = self.state.read().await;
            let position = state.queue_position.or(state.queue_state.selected).unwrap_or(0);
            (state.now_playing.state, position, state.playing_radio)
        };
        match playback {
            PlaybackState::Paused => { let _ = self.resume_playback().await; }
            // Nothing to restart in a live stream
            PlaybackState::Playing if radio => {}
            _ => { let _ = self.play_queue_position(position).await; }
        }
    }

    async fn equalizer_changed(&mut self, save: bool) {
        if save { self.save_equalizer_config().await; }
        self.schedule_equalizer_apply_debounced();
    }

    async fn save_equalizer_config(&mut self) {
        let mut state = self.state.write().await;
        state.config.equalizer_enabled = state.settings_state.equalizer_enabled;
        state.config.equalizer_preset = state.settings_state.equalizer_preset_name().to_string();
        if let Err(e) = state.config.save() {
            state.notify_error(format!("Failed to save config: {}", e));
        }
    }

    /// Play or add to the queue everything in an artist, album or playlist
    fn open_collection(&mut self, collection: Collection, name: String, play: bool) {
        let Some(client) = self.subsonic.clone() else { return };
        if play { self.play_request += 1; }
        let request = self.play_request;
        let (shared, events) = (self.state.clone(), self.events_tx.clone());
        tokio::spawn(async move {
            let result = match &collection {
                Collection::Album(id) => client.get_album(id).await.map(|(_, songs)| songs),
                Collection::Playlist(id) => client.get_playlist(id).await.map(|(_, songs)| songs),
                Collection::Artist(id) => async {
                    let mut songs = Vec::new();
                    for album in client.get_artist(id).await?.1 {
                        songs.extend(client.get_album(&album.id).await?.1);
                    }
                    Ok(songs)
                }.await,
            };
            match result {
                Ok(songs) if songs.is_empty() => shared.write().await.notify_error(format!("No songs in {}", name)),
                Ok(songs) if play => { let _ = events.send(library::AppEvent::PlaySongs { request, name, songs }); }
                Ok(songs) => {
                    let mut state = shared.write().await;
                    state.notify(format!("Added {} songs from {}", songs.len(), name));
                    state.queue.extend(songs);
                }
                Err(e) => shared.write().await.notify_error(format!("Failed to load {}: {}", name, e)),
            }
        });
    }
}

impl SettingsState {
    /// Change a band in the custom preset, created from the current one when needed
    fn set_custom_band(&mut self, band: usize, gain: f32) {
        if self.equalizer_preset_name() != CUSTOM_PRESET {
            let preset = EqualizerPreset {
                name: CUSTOM_PRESET.to_string(),
                bands: self.current_equalizer_preset().bands,
            };
            self.equalizer_presets.retain(|p| p.name != CUSTOM_PRESET);
            self.equalizer_presets.push(preset);
            self.equalizer_presets.sort_by_key(|p| p.name.to_lowercase());
            self.set_equalizer_preset_by_name(CUSTOM_PRESET);
        }
        if let Some(value) = self.current_equalizer_preset_mut().bands.get_mut(band) {
            *value = gain.clamp(-20.0, 20.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(ids: &[&str]) -> App {
        let mut config = Config::new();
        // Nothing in the user's folders may change
        config.path = Some(std::env::temp_dir().join(format!("alquife-test-{}.toml", std::process::id())));
        config.cache_size_gb = 0;
        let app = App::new(config);
        app.state.try_write().unwrap().queue = ids.iter()
            .map(|id| serde_json::from_str(&format!(r#"{{"id":"{id}","title":"{id}"}}"#)).unwrap()).collect();
        app
    }

    fn ids(app: &App) -> Vec<String> {
        app.state.try_read().unwrap().queue.iter().map(|s| s.id.clone()).collect()
    }

    #[tokio::test]
    async fn stop_keeps_the_queue_and_its_position() {
        let mut app = app(&["a", "b"]);
        {
            let mut state = app.state.write().await;
            state.queue_position = Some(1);
            state.now_playing.state = PlaybackState::Playing;
        }
        app.handle_action(UserAction::Stop).await;
        let state = app.state.read().await;
        assert_eq!(state.now_playing.state, PlaybackState::Stopped);
        assert_eq!((state.queue.len(), state.queue_position), (2, Some(1)));
    }

    #[tokio::test]
    async fn several_songs_are_removed_at_once() {
        let mut app = app(&["a", "b", "c", "d", "e"]);
        app.state.write().await.queue_position = Some(3);
        app.handle_action(UserAction::RemoveFromQueue(vec![0, 4, 2, 2, 99])).await;
        assert_eq!(ids(&app), ["b", "d"]);
        assert_eq!(app.state.read().await.queue_position, Some(1));
    }

    #[test]
    fn moving_a_slider_does_not_modify_the_preset() {
        let mut settings = SettingsState::default();
        settings.set_custom_band(3, 99.0);
        settings.set_custom_band(4, -6.0);
        assert_eq!(settings.equalizer_presets.iter().find(|p| p.name == "Flat").unwrap().bands, [0.0; 10]);
        assert_eq!(settings.equalizer_preset_name(), CUSTOM_PRESET);
        assert_eq!(settings.current_equalizer_preset().bands[3..5], [20.0, -6.0]);
        assert_eq!(settings.equalizer_presets.len(), 2);
    }
}
