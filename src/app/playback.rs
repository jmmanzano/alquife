use tracing::{debug, error, info, warn};

use crate::error::AudioError;
use crate::subsonic::models::InternetRadioStation;

use super::*;

/// Reconnection attempts for a radio station before giving up
const MAX_RADIO_RETRIES: u8 = 5;

fn correct_if_different(state: &mut AppState, song_id: &str, seconds: f64) {
    let known = state.now_playing.song.as_ref().filter(|s| s.id == song_id).and_then(|s| s.duration);
    if known.is_none_or(|known| (f64::from(known) - seconds).abs() > 1.5) {
        state.correct_duration(song_id, seconds);
    }
}

// ── Audio dispatch helpers -- delegate to FFmpeg ──────────────

impl App {
    fn audio_loadfile(&mut self, url: &str) -> Result<(), AudioError> {
        self.ffmpeg.loadfile(url)
    }
    fn audio_loadfile_append(&mut self, url: &str) -> Result<(), AudioError> {
        self.ffmpeg.loadfile_append(url)
    }
    fn audio_pause(&mut self) -> Result<(), AudioError> {
        self.ffmpeg.pause()
    }
    fn audio_resume(&mut self) -> Result<(), AudioError> {
        self.ffmpeg.resume()
    }
    fn audio_toggle_pause(&mut self) -> Result<bool, AudioError> {
        self.ffmpeg.toggle_pause()
    }
    fn audio_stop(&mut self) -> Result<(), AudioError> {
        self.ffmpeg.stop()
    }
    pub(super) fn audio_seek(&mut self, pos: f64) -> Result<(), AudioError> {
        self.ffmpeg.seek(pos)
    }
    pub(super) fn audio_seek_relative(&mut self, offset: f64) -> Result<(), AudioError> {
        self.ffmpeg.seek_relative(offset)
    }
    pub(super) fn audio_set_volume(&mut self, vol: i32) -> Result<(), AudioError> {
        self.ffmpeg.set_volume(vol)
    }
    fn audio_get_time_pos(&mut self) -> Result<f64, AudioError> {
        self.ffmpeg.get_time_pos()
    }
    fn audio_get_duration(&mut self) -> Result<f64, AudioError> {
        self.ffmpeg.get_duration()
    }
    fn audio_get_sample_rate(&mut self) -> Result<Option<u32>, AudioError> {
        self.ffmpeg.get_sample_rate()
    }
    fn audio_get_bit_depth(&mut self) -> Result<Option<u32>, AudioError> {
        self.ffmpeg.get_bit_depth()
    }
    fn audio_get_audio_format(&mut self) -> Result<Option<String>, AudioError> {
        self.ffmpeg.get_audio_format()
    }
    fn audio_get_channels(&mut self) -> Result<Option<String>, AudioError> {
        self.ffmpeg.get_channels()
    }
    fn audio_is_running(&self) -> bool {
        self.ffmpeg.is_running()
    }
    fn audio_get_playlist_count(&mut self) -> Result<usize, AudioError> {
        self.ffmpeg.get_playlist_count()
    }
    fn audio_get_playlist_pos(&mut self) -> Result<Option<i64>, AudioError> {
        self.ffmpeg.get_playlist_pos()
    }
    fn audio_playlist_remove(&mut self, idx: usize) -> Result<(), AudioError> {
        self.ffmpeg.playlist_remove(idx)
    }
    pub(super) fn audio_set_equalizer_filter(&mut self, filter: Option<String>) -> Result<(), AudioError> {
        self.ffmpeg.set_equalizer_filter(filter)
    }
}

impl App {
    fn song_passes_min_queue_rating(song: &crate::subsonic::models::Child, min_rating: u8) -> bool {
        if min_rating == 0 {
            return true;
        }

        match song.user_rating {
            Some(rating) => rating >= min_rating,
            None => true,
        }
    }

    async fn find_next_playable_position_from(&self, start: usize) -> Option<usize> {
        let state = self.state.read().await;
        let min_rating = state.queue_state.min_playback_rating.min(5);

        (start..state.queue.len())
            .find(|&idx| Self::song_passes_min_queue_rating(&state.queue[idx], min_rating) && Self::is_available(&state, &state.queue[idx]))
    }

    async fn find_prev_playable_position_before(&self, before: usize) -> Option<usize> {
        let state = self.state.read().await;
        let min_rating = state.queue_state.min_playback_rating.min(5);

        (0..before)
            .rev()
            .find(|&idx| Self::song_passes_min_queue_rating(&state.queue[idx], min_rating) && Self::is_available(&state, &state.queue[idx]))
    }

    /// Without a connection only the cached songs can be played
    fn is_available(state: &AppState, song: &crate::subsonic::models::Child) -> bool {
        state.connected || crate::cache::SongCache::peek(&state.config, &song.id).is_some()
    }

    async fn maybe_extend_queue_with_similar(&mut self) {
        let non_stop_mode = {
            let state = self.state.read().await;
            state.settings_state.non_stop_mode
        };
        if !non_stop_mode {
            self.last_auto_similar_seed_id = None;
            return;
        }

        let (seed_song, is_last_in_queue) = {
            let state = self.state.read().await;
            let Some(current_pos) = state.queue_position else {
                return;
            };
            let Some(song) = state.queue.get(current_pos).cloned() else {
                return;
            };
            (song, current_pos + 1 == state.queue.len())
        };

        if !is_last_in_queue {
            self.last_auto_similar_seed_id = None;
            return;
        }

        if self.last_auto_similar_seed_id.as_deref() == Some(seed_song.id.as_str()) {
            return;
        }
        self.last_auto_similar_seed_id = Some(seed_song.id.clone());

        let Some(client) = self.subsonic.clone() else {
            return;
        };

        let existing_ids = {
            let state = self.state.read().await;
            state
                .queue
                .iter()
                .map(|song| song.id.clone())
                .collect::<std::collections::HashSet<_>>()
        };

        let shared = self.state.clone();
        tokio::spawn(async move { match client.get_similar_songs(&seed_song.id, 10).await {
            Ok(mut similar) => {
                similar.retain(|song| song.id != seed_song.id && !existing_ids.contains(&song.id));

                if similar.is_empty() {
                    info!("No similar songs available to extend queue");
                    return;
                }

                let added = similar.len();
                {
                    let mut state = shared.write().await;
                    // The queue was replaced or extended in the meantime
                    if state.queue.last().map(|s| s.id.as_str()) != Some(seed_song.id.as_str()) { return; }
                    state.queue.extend(similar);
                    state.notify(format!("Auto-added {} similar songs", added));
                }

                info!(
                    "Auto-extended queue with {} similar songs from seed '{}'",
                    added, seed_song.title
                );

            }
            Err(e) => {
                warn!("Failed to fetch similar songs: {}", e);
            }
        } });
    }

    /// Update playback position and audio info from FFmpeg
    pub(super) async fn update_playback_info(&mut self) {
        // Only update if something should be playing
        let state = self.state.read().await;
        let is_playing = state.now_playing.state == PlaybackState::Playing;
        let is_active = is_playing || state.now_playing.state == PlaybackState::Paused;
        drop(state);

        if !is_active || !self.audio_is_running() {
            return;
        }

        // Check for track advancement
        if is_playing {
            self.maybe_extend_queue_with_similar().await;

            // Re-preload if the appended track was lost
            if let Ok(count) = self.audio_get_playlist_count() {
                if count == 1 {
                    let state = self.state.read().await;
                    let min_rating = state.queue_state.min_playback_rating.min(5);
                    if let Some(pos) = state.queue_position {
                        let has_next_playable = ((pos + 1)..state.queue.len()).any(|idx| {
                            Self::song_passes_min_queue_rating(&state.queue[idx], min_rating)
                        });
                        if has_next_playable {
                            drop(state);
                            debug!("Playlist count is 1, re-preloading next track");
                            self.preload_next_track(pos).await;
                        }
                    }
                }
            }

            // Check if FFmpeg advanced to next track in playlist (gapless transition)
            if let Ok(Some(current_pos)) = self.audio_get_playlist_pos() {
                if current_pos == 1 {
                    // Gapless advance happened - update our state to match
                    let state = self.state.read().await;
                    if let Some(current_pos) = state.queue_position {
                        let min_rating = state.queue_state.min_playback_rating.min(5);
                        let next_pos = ((current_pos + 1)..state.queue.len()).find(|&idx| {
                            Self::song_passes_min_queue_rating(&state.queue[idx], min_rating)
                        });
                        if let Some(next_pos) = next_pos {
                            drop(state);
                            info!("Gapless advancement to track {}", next_pos);

                            // Update state - keep audio properties since they'll be similar
                            // for gapless transitions (same album, same format)
                            let (gapless_song, notifications_enabled) = {
                                let mut state = self.state.write().await;
                                state.queue_position = Some(next_pos);
                                let song = state.queue.get(next_pos).cloned();
                                if let Some(ref s) = song {
                                    state.now_playing.song = Some(s.clone());
                                    state.now_playing.position = 0.0;
                                    state.now_playing.duration = s.duration.unwrap_or(0) as f64;
                                    // Don't reset audio properties - let them update naturally
                                    // This avoids triggering PipeWire rate changes unnecessarily
                                }
                                (song, state.settings_state.notifications_enabled)
                            };

                            if let Some(ref song) = gapless_song {
                                if notifications_enabled {
                                    Self::send_song_notification(song);
                                }
                                self.cache_songs(vec![song.clone()], false).await;
                            }

                            // Remove the finished track (index 0) from FFmpeg's playlist
                            // This is less disruptive than playlist_clear during playback
                            let _ = self.audio_playlist_remove(0);

                            // Preload the next track for continued gapless playback
                            self.preload_next_track(next_pos).await;
                            return;
                        }
                    }
                    drop(state);
                }
            }

            // Check if the track was heard to the end
            if self.ffmpeg.is_drained() {
                if self.state.read().await.playing_radio {
                    self.handle_radio_drop().await;
                    return;
                }
                if !self.ffmpeg.has_audio() {
                    let mut state = self.state.write().await;
                    let title = state.now_playing.song.as_ref().map(|s| s.title.clone()).unwrap_or_default();
                    warn!("No audio could be decoded from '{}'", title);
                    state.notify_error(format!("Could not play: {}", title));
                }
                info!("Track ended, advancing to next");
                let _ = self.next_track().await;
                return;
            }
        }
        if self.radio_retries > 0 && self.audio_get_time_pos().is_ok_and(|p| p > 15.0) {
            // The station has been sounding for a while: forget the past cuts
            self.radio_retries = 0;
        }

        // Get position from FFmpeg
        if let Ok(position) = self.audio_get_time_pos() {
            let mut state = self.state.write().await;
            state.now_playing.position = position;
        }

        self.update_real_duration().await;

        // Get audio properties - keep polling until we get valid values
        // MPV may not have them ready immediately when playback starts
        {
            let state = self.state.read().await;
            let need_sample_rate = state.now_playing.sample_rate.is_none() && !self.ffmpeg.is_loading();
            drop(state);

            if need_sample_rate {
                // Try to get audio properties from FFmpeg
                let sample_rate = self.audio_get_sample_rate().ok().flatten();
                let bit_depth = self.audio_get_bit_depth().ok().flatten();
                let format = self.audio_get_audio_format().ok().flatten();
                let channels = self.audio_get_channels().ok().flatten();

                // Only update if we got a valid sample rate (indicates audio is ready)
                if let Some(rate) = sample_rate {
                    // Only switch PipeWire sample rate if it's actually different
                    // This avoids unnecessary rate switches during gapless playback
                    // of albums with the same sample rate
                    let current_pw_rate = self.pipewire.get_current_rate();
                    if current_pw_rate != Some(rate) {
                        info!("Sample rate change: {:?} -> {} Hz", current_pw_rate, rate);
                        if let Err(e) = self.pipewire.set_rate(rate) {
                            warn!("Failed to set PipeWire sample rate: {}", e);
                        }
                    } else {
                        debug!(
                            "Sample rate unchanged at {} Hz, skipping PipeWire switch",
                            rate
                        );
                    }

                    let mut state = self.state.write().await;
                    state.now_playing.sample_rate = Some(rate);
                    state.now_playing.bit_depth = bit_depth;
                    state.now_playing.format = format;
                    state.now_playing.channels = channels;
                }
            }
        }

    }

    /// Start the track that was loading, and report audio problems
    pub(super) async fn poll_audio(&mut self) {
        if let Err(e) = self.ffmpeg.poll() {
            self.playback_failed(e).await;
        }
        let route_error = self.ffmpeg.route_error();
        if route_error != self.last_route_error {
            if let Some(e) = &route_error {
                self.state.write().await.notify_for(
                    format!("Not playing on the selected device: {}", e), true, Duration::from_secs(5),
                );
            }
            self.last_route_error = route_error;
        }
    }

    async fn playback_failed(&mut self, e: AudioError) {
        error!("Failed to play: {}", e);
        let _ = self.audio_stop();
        let mut state = self.state.write().await;
        state.now_playing.state = PlaybackState::Stopped;
        state.now_playing.position = 0.0;
        state.playing_radio = false;
        state.notify_error(format!("Audio error: {}", e));
    }

    /// Stop at the end of the queue, keeping the queue
    pub(super) async fn stop_at_end(&mut self, message: Option<&str>) {
        let _ = self.audio_stop();
        let mut state = self.state.write().await;
        state.now_playing.state = PlaybackState::Stopped;
        state.now_playing.position = 0.0;
        if let Some(message) = message {
            state.notify(message);
        }
    }

    /// The radio stream ended: reconnect a few times before giving up
    async fn handle_radio_drop(&mut self) {
        match self.radio_retry_at {
            None if self.radio_retries >= MAX_RADIO_RETRIES => {
                warn!("Radio stream lost");
                self.stop_at_end(None).await;
                let mut state = self.state.write().await;
                state.playing_radio = false;
                state.notify_for("The station is not responding; playback stopped", true, Duration::from_secs(5));
            }
            None => {
                self.radio_retries += 1;
                let wait = Duration::from_secs(2 * u64::from(self.radio_retries));
                self.radio_retry_at = Some(std::time::Instant::now() + wait);
                info!("Radio stream ended, reconnecting in {:?}", wait);
                self.state.write().await.notify_for(
                    format!("Radio disconnected, reconnecting ({}/{})", self.radio_retries, MAX_RADIO_RETRIES), true, wait,
                );
            }
            Some(at) if std::time::Instant::now() >= at => {
                self.radio_retry_at = None;
                if let Some(url) = self.ffmpeg.get_current_url() {
                    if let Err(e) = self.audio_loadfile(&url) {
                        self.playback_failed(e).await;
                    }
                }
            }
            Some(_) => {}
        }
    }

    /// Replace the duration given by the server with the real one when they differ.
    /// Files without a VBR header can be reported as several times longer.
    async fn update_real_duration(&mut self) {
        let (id, config) = {
            let state = self.state.read().await;
            if state.playing_radio { return; }
            let Some(song) = &state.now_playing.song else { return };
            (song.id.clone(), state.config.clone())
        };
        if self.measured_song.as_deref() == Some(id.as_str()) { return; }

        if let Some(path) = crate::cache::SongCache::peek(&config, &id) {
            self.measured_song = Some(id.clone());
            let shared = self.state.clone();
            tokio::spawn(async move {
                let measured = tokio::task::spawn_blocking(move || FfmpegController::measure_duration(&path)).await;
                if let Ok(Some(seconds)) = measured {
                    correct_if_different(&mut *shared.write().await, &id, seconds);
                }
            });
            return;
        }
        // Not cached: the length is known when the whole song has been decoded
        let decoded = self.audio_get_duration().unwrap_or(0.0);
        if decoded > 0.0 {
            self.measured_song = Some(id.clone());
            correct_if_different(&mut *self.state.write().await, &id, decoded);
        }
    }

    /// Toggle play/pause
    pub(super) async fn toggle_pause(&mut self) -> Result<(), Error> {
        let state = self.state.read().await;
        let is_playing = state.now_playing.state == PlaybackState::Playing;
        let is_paused = state.now_playing.state == PlaybackState::Paused;
        drop(state);

        if !is_playing && !is_paused {
            return Ok(());
        }

        match self.audio_toggle_pause() {
            Ok(now_paused) => {
                let mut state = self.state.write().await;
                if now_paused {
                    state.now_playing.state = PlaybackState::Paused;
                    debug!("Paused playback");
                } else {
                    state.now_playing.state = PlaybackState::Playing;
                    debug!("Resumed playback");
                }
            }
            Err(e) => {
                error!("Failed to toggle pause: {}", e);
            }
        }
        Ok(())
    }

    /// Pause playback (only if currently playing)
    pub(super) async fn pause_playback(&mut self) -> Result<(), Error> {
        let state = self.state.read().await;
        if state.now_playing.state != PlaybackState::Playing {
            return Ok(());
        }
        drop(state);

        match self.audio_pause() {
            Ok(()) => {
                let mut state = self.state.write().await;
                state.now_playing.state = PlaybackState::Paused;
                debug!("Paused playback");
            }
            Err(e) => {
                error!("Failed to pause: {}", e);
            }
        }
        Ok(())
    }

    /// Resume playback (only if currently paused)
    pub(super) async fn resume_playback(&mut self) -> Result<(), Error> {
        let state = self.state.read().await;
        if state.now_playing.state != PlaybackState::Paused {
            return Ok(());
        }
        drop(state);

        match self.audio_resume() {
            Ok(()) => {
                let mut state = self.state.write().await;
                state.now_playing.state = PlaybackState::Playing;
                debug!("Resumed playback");
            }
            Err(e) => {
                error!("Failed to resume: {}", e);
            }
        }
        Ok(())
    }

    /// Play next track in queue
    pub(super) async fn next_track(&mut self) -> Result<(), Error> {
        let state = self.state.read().await;
        let queue_len = state.queue.len();
        let current_pos = state.queue_position;
        let next_after_removed = state.next_after_removed;
        let connected = state.connected;
        let playing_radio = state.playing_radio;
        let repeat = state.config.repeat_queue;
        drop(state);

        if queue_len == 0 {
            // The last song was removed from the queue while it was playing
            if !playing_radio && self.ffmpeg.is_idle() {
                self.stop_at_end(None).await;
            }
            return Ok(());
        }

        // If the current song was removed from the queue, continue with the one after it
        let Some(start) = current_pos.map(|pos| pos + 1).or(next_after_removed) else {
            info!("Reached end of queue");
            self.stop_at_end(None).await;
            return Ok(());
        };

        let mut next_pos = self.find_next_playable_position_from(start).await;
        if next_pos.is_none() && repeat {
            next_pos = self.find_next_playable_position_from(0).await;
        }
        let Some(next_pos) = next_pos else {
            info!("No more playable songs in the queue");
            let message = if start >= queue_len {
                None
            } else if connected {
                Some("No more playable songs for the current min rating filter")
            } else {
                Some("Offline: no more cached songs in the queue")
            };
            self.stop_at_end(message).await;
            return Ok(());
        };

        if !self.start_queue_position(next_pos).await {
            self.stop_at_end(None).await;
        }
        Ok(())
    }

    /// Play previous track in queue (or restart current if < 3 seconds in)
    pub(super) async fn prev_track(&mut self) -> Result<(), Error> {
        let state = self.state.read().await;
        let queue_len = state.queue.len();
        let current_pos = state.queue_position;
        let position = state.now_playing.position;
        drop(state);

        if queue_len == 0 {
            return Ok(());
        }

        if position < 3.0 {
            if let Some(pos) = current_pos {
                if pos > 0 {
                    if let Some(prev_pos) = self.find_prev_playable_position_before(pos).await {
                        return self.play_queue_position(prev_pos).await;
                    }
                }
            }
            if let Err(e) = self.audio_seek(0.0) {
                error!("Failed to restart track: {}", e);
            } else {
                let mut state = self.state.write().await;
                state.now_playing.position = 0.0;
            }
            return Ok(());
        }

        debug!("Restarting current track (position: {:.1}s)", position);
        if let Err(e) = self.audio_seek(0.0) {
            error!("Failed to restart track: {}", e);
        } else {
            let mut state = self.state.write().await;
            state.now_playing.position = 0.0;
        }
        Ok(())
    }

    /// Play a specific position in the queue
    pub(super) async fn play_queue_position(&mut self, pos: usize) -> Result<(), Error> {
        self.start_queue_position(pos).await;
        Ok(())
    }

    /// Play the first playable song from `pos` on. Returns whether one could be started.
    async fn start_queue_position(&mut self, pos: usize) -> bool {
        let Some(play_pos) = self.find_next_playable_position_from(pos).await else {
            let mut state = self.state.write().await;
            if state.connected {
                state.notify("No playable songs match current min rating filter");
            } else {
                state.notify_error("Offline: this song and the following ones are not cached");
            }
            return false;
        };

        let state = self.state.read().await;
        let song = match state.queue.get(play_pos) {
            Some(s) => s.clone(),
            None => return false,
        };
        drop(state);

        let (config, connected) = { let state = self.state.read().await; (state.config.clone(), state.connected) };
        let local = crate::cache::SongCache::lookup(&config, &song.id);
        let stream_url = if let Some(path) = local {
            path.to_string_lossy().into_owned()
        } else if !connected {
            self.state.write().await.notify_error("Song is not cached and the server is offline");
            return false;
        } else if let Some(ref client) = self.subsonic {
            match client.get_stream_url(&song.id) {
                Ok(url) => url,
                Err(e) => {
                    error!("Failed to get stream URL: {}", e);
                    let mut state = self.state.write().await;
                    state.notify_error(format!("Failed to get stream URL: {}", e));
                    return false;
                }
            }
        } else {
            return false;
        };

        let notifications_enabled = {
            let mut state = self.state.write().await;
            state.queue_position = Some(play_pos);
            state.next_after_removed = None;
            state.playing_radio = false;
            state.now_playing.song = Some(song.clone());
            state.now_playing.state = PlaybackState::Playing;
            state.now_playing.position = 0.0;
            state.now_playing.duration = song.duration.unwrap_or(0) as f64;
            state.now_playing.sample_rate = None;
            state.now_playing.bit_depth = None;
            state.now_playing.format = None;
            state.now_playing.channels = None;
            state.settings_state.notifications_enabled
        };

        if notifications_enabled {
            Self::send_song_notification(&song);
        }

        self.last_auto_similar_seed_id = None;

        info!("Playing: {} (queue pos {})", song.title, play_pos);
        self.play_request += 1;
        self.measured_song = None;
        self.radio_retries = 0;
        self.radio_retry_at = None;
        if let Err(e) = self.audio_loadfile(&stream_url) {
            self.playback_failed(e).await;
            return false;
        }

        if connected && crate::cache::SongCache::lookup(&config, &song.id).is_none() {
            self.cache_songs(vec![song], false).await;
        }

        self.preload_next_track(play_pos).await;

        true
    }

    /// Pre-load the next track into FFmpeg's playlist for gapless playback
    pub(super) async fn preload_next_track(&mut self, current_pos: usize) {
        let state = self.state.read().await;
        let min_rating = state.queue_state.min_playback_rating.min(5);
        let next_pos = ((current_pos + 1)..state.queue.len()).find(|&idx| {
            Self::song_passes_min_queue_rating(&state.queue[idx], min_rating)
        });

        let Some(next_pos) = next_pos else {
            return;
        };

        let next_song = match state.queue.get(next_pos) {
            Some(s) => s.clone(),
            None => return,
        };
        let config = state.config.clone();
        let connected = state.connected;
        drop(state);

        {
            let url = crate::cache::SongCache::lookup(&config, &next_song.id)
                .map(|p| p.to_string_lossy().into_owned())
                .or_else(|| if connected { self.subsonic.as_ref().and_then(|c| c.get_stream_url(&next_song.id).ok()) } else { None });
            if let Some(url) = url {
                debug!("Pre-loading next track for gapless: {}", next_song.title);
                if let Err(e) = self.audio_loadfile_append(&url) {
                    debug!("Failed to pre-load next track: {}", e);
                } else if let Ok(count) = self.audio_get_playlist_count() {
                    if count < 2 {
                        warn!(
                            "Preload may have failed: playlist count is {} (expected 2)",
                            count
                        );
                    } else {
                        debug!("Preload confirmed: playlist count is {}", count);
                    }
                }
            }
        }
    }

    /// Stop playback and clear the queue
    pub(super) async fn stop_playback(&mut self) -> Result<(), Error> {
        let _ = self.audio_stop();
        self.last_auto_similar_seed_id = None;
        self.play_request += 1;

        let mut state = self.state.write().await;
        state.now_playing.state = PlaybackState::Stopped;
        state.now_playing.song = None;
        state.now_playing.position = 0.0;
        state.now_playing.duration = 0.0;
        state.now_playing.sample_rate = None;
        state.now_playing.bit_depth = None;
        state.now_playing.format = None;
        state.now_playing.channels = None;
        state.queue.clear();
        state.queue_position = None;
        state.queue_state.selected = None;
        state.next_after_removed = None;
        state.playing_radio = false;
        Ok(())
    }

    /// Play an internet radio station (direct stream, no queue)
    pub(super) async fn play_radio_station(&mut self, station: &InternetRadioStation) -> Result<(), Error> {
        // Stop any current playback first
        let _ = self.audio_stop();
        self.last_auto_similar_seed_id = None;
        self.play_request += 1;
        self.radio_retries = 0;
        self.radio_retry_at = None;

        let stream_url = station.stream_url.clone();

        // Create a pseudo-song for NowPlaying display
        let pseudo_song = crate::subsonic::models::Child {
            id: station.id.clone(),
            parent: None,
            is_dir: false,
            title: station.name.clone(),
            album: Some("Internet Radio".to_string()),
            album_id: None,
            artist: station.home_page_url.clone().or_else(|| Some("Radio".to_string())),
            track: None,
            year: None,
            genre: None,
            cover_art: None,
            size: None,
            content_type: None,
            suffix: None,
            duration: None,
            bit_rate: None,
            path: None,
            disc_number: None,
            user_rating: None,
            average_rating: None,
            starred: None,
        };

        {
            let mut state = self.state.write().await;
            state.playing_radio = true;
            state.queue.clear();
            state.queue_position = None;
            state.next_after_removed = None;
            state.now_playing.song = Some(pseudo_song.clone());
            state.now_playing.state = PlaybackState::Playing;
            state.now_playing.position = 0.0;
            state.now_playing.duration = 0.0;
            state.now_playing.sample_rate = None;
            state.now_playing.bit_depth = None;
            state.now_playing.format = None;
            state.now_playing.channels = None;
        }

        info!("Playing radio station: {}", station.name);
        if let Err(e) = self.audio_loadfile(&stream_url) {
            error!("Failed to play radio station: {}", e);
            let mut state = self.state.write().await;
            state.notify_error(format!("Radio error: {}", e));
            state.now_playing.state = PlaybackState::Stopped;
            state.now_playing.song = None;
            state.playing_radio = false;
            return Ok(());
        }

        let mut state = self.state.write().await;
        state.notify(format!("Playing: {}", station.name));
        Ok(())
    }

    /// Send a desktop notification for the currently playing song.
    /// Does nothing if notifications are disabled or the OS call fails.
    pub(super) fn send_song_notification(song: &crate::subsonic::models::Child) {
        let summary = "Now Playing".to_string();
        let body = match &song.artist {
            Some(artist) => format!("{}\n{}", song.title, artist),
            None => song.title.clone(),
        };
        std::thread::spawn(move || {
            let _ = notify_rust::Notification::new()
                .summary(&summary)
                .body(&body)
                .show();
        });
    }
}
