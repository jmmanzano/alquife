//! MPRIS2 D-Bus server implementation

use std::sync::Mutex;

use mpris_server::{
    zbus::{fdo, Result},
    LoopStatus, Metadata, PlaybackRate, PlaybackStatus, PlayerInterface, Property, RootInterface,
    Server, Time, TrackId, Volume,
};
use tokio::sync::mpsc;
use tracing::info;
use url::Url;

use crate::app::actions::AudioAction;
use crate::app::state::{AppState, PlaybackState, SharedState};
use crate::config::Config;
use crate::subsonic::auth::generate_auth_params;
use crate::subsonic::models::Child;

/// API version for Subsonic
const API_VERSION: &str = "1.16.1";
/// Client name for Subsonic
const CLIENT_NAME: &str = "alquife";

/// Build a cover art URL from config and cover art ID.
///
/// The authentication changes every time it is generated, so the last URL is kept:
/// desktops download the cover again whenever its URL changes.
fn build_cover_art_url(config: &Config, cover_art_id: &str) -> Option<String> {
    static LAST: Mutex<Option<([String; 4], String)>> = Mutex::new(None);

    if config.base_url.is_empty() || cover_art_id.is_empty() {
        return None;
    }

    let key = [&config.base_url, &config.username, &config.password, cover_art_id].map(|s| s.to_string());
    let mut last = LAST.lock().unwrap();
    if let Some((last_key, url)) = last.as_ref() {
        if *last_key == key {
            return Some(url.clone());
        }
    }

    let (salt, token) = generate_auth_params(&config.password);
    let mut url = Url::parse(&format!("{}/rest/getCoverArt", config.base_url.trim_end_matches('/'))).ok()?;

    url.query_pairs_mut()
        .append_pair("id", cover_art_id)
        .append_pair("u", &config.username)
        .append_pair("t", &token)
        .append_pair("s", &salt)
        .append_pair("v", API_VERSION)
        .append_pair("c", CLIENT_NAME);

    let url = url.to_string();
    *last = Some((key, url.clone()));
    Some(url)
}

fn playback_status(state: PlaybackState) -> PlaybackStatus {
    match state {
        PlaybackState::Playing => PlaybackStatus::Playing,
        PlaybackState::Paused => PlaybackStatus::Paused,
        PlaybackState::Stopped => PlaybackStatus::Stopped,
    }
}

fn can_go_next(state: &AppState) -> bool {
    state.queue_position.map(|p| p + 1).or(state.next_after_removed).is_some_and(|p| p < state.queue.len())
}

fn can_go_previous(state: &AppState) -> bool {
    state.queue_position.is_some_and(|p| p > 0)
}

/// The song that is sounding, even if it is a radio or was removed from the queue
fn current_song(state: &AppState) -> Option<&Child> {
    state.now_playing.song.as_ref().or_else(|| state.current_song())
}

fn build_metadata(state: &AppState) -> Metadata {
    let mut metadata = Metadata::new();
    let Some(song) = current_song(state) else { return metadata };

    metadata.set_trackid(TrackId::try_from(format!("/org/mpris/MediaPlayer2/Track/{}", song.id)).ok());
    metadata.set_title(Some(song.title.clone()));
    metadata.set_artist(song.artist.clone().map(|a| vec![a]));
    metadata.set_album(song.album.clone());
    if let Some(duration) = song.duration {
        metadata.set_length(Some(Time::from_micros(i64::from(duration) * 1_000_000)));
    }
    if let Some(track) = song.track {
        metadata.set_track_number(Some(track));
    }
    if let Some(disc) = song.disc_number {
        metadata.set_disc_number(Some(disc));
    }
    if let Some(url) = song.cover_art.as_ref().and_then(|id| build_cover_art_url(&state.config, id)) {
        metadata.set_art_url(Some(url));
    }
    metadata
}

/// What other programs were last told, to announce only the changes
#[derive(Clone, PartialEq)]
pub struct MprisSnapshot {
    status: PlaybackState,
    can_go_next: bool,
    can_go_previous: bool,
    volume: i32,
    song: Option<(String, Option<i32>)>,
}

impl MprisSnapshot {
    fn new(state: &AppState) -> Self {
        Self {
            status: state.now_playing.state,
            can_go_next: can_go_next(state),
            can_go_previous: can_go_previous(state),
            volume: state.volume,
            song: current_song(state).map(|s| (s.id.clone(), s.duration)),
        }
    }
}

/// MPRIS server instance name
const PLAYER_NAME: &str = "alquife";

/// MPRIS2 player implementation
pub struct MprisPlayer {
    state: SharedState,
    audio_tx: mpsc::Sender<AudioAction>,
}

impl MprisPlayer {
    pub fn new(state: SharedState, audio_tx: mpsc::Sender<AudioAction>) -> Self {
        Self { state, audio_tx }
    }
}

impl RootInterface for MprisPlayer {
    async fn raise(&self) -> fdo::Result<()> {
        // We're a terminal app, can't raise
        Ok(())
    }

    async fn quit(&self) -> fdo::Result<()> {
        let mut state = self.state.write().await;
        state.should_quit = true;
        Ok(())
    }

    async fn can_quit(&self) -> fdo::Result<bool> {
        Ok(true)
    }

    async fn fullscreen(&self) -> fdo::Result<bool> {
        Ok(false)
    }

    async fn set_fullscreen(&self, _fullscreen: bool) -> Result<()> {
        Ok(())
    }

    async fn can_set_fullscreen(&self) -> fdo::Result<bool> {
        Ok(false)
    }

    async fn can_raise(&self) -> fdo::Result<bool> {
        Ok(false)
    }

    async fn has_track_list(&self) -> fdo::Result<bool> {
        Ok(false)
    }

    async fn identity(&self) -> fdo::Result<String> {
        Ok("Alquife".to_string())
    }

    async fn desktop_entry(&self) -> fdo::Result<String> {
        Ok("alquife".to_string())
    }

    async fn supported_uri_schemes(&self) -> fdo::Result<Vec<String>> {
        Ok(vec!["http".to_string(), "https".to_string()])
    }

    async fn supported_mime_types(&self) -> fdo::Result<Vec<String>> {
        Ok(vec![
            "audio/mpeg".to_string(),
            "audio/flac".to_string(),
            "audio/ogg".to_string(),
            "audio/wav".to_string(),
            "audio/x-wav".to_string(),
        ])
    }
}

impl PlayerInterface for MprisPlayer {
    async fn next(&self) -> fdo::Result<()> {
        let _ = self.audio_tx.send(AudioAction::Next).await;
        Ok(())
    }

    async fn previous(&self) -> fdo::Result<()> {
        let _ = self.audio_tx.send(AudioAction::Previous).await;
        Ok(())
    }

    async fn pause(&self) -> fdo::Result<()> {
        let _ = self.audio_tx.send(AudioAction::Pause).await;
        Ok(())
    }

    async fn play_pause(&self) -> fdo::Result<()> {
        let _ = self.audio_tx.send(AudioAction::TogglePause).await;
        Ok(())
    }

    async fn stop(&self) -> fdo::Result<()> {
        let _ = self.audio_tx.send(AudioAction::Stop).await;
        Ok(())
    }

    async fn play(&self) -> fdo::Result<()> {
        let _ = self.audio_tx.send(AudioAction::Resume).await;
        Ok(())
    }

    async fn seek(&self, offset: Time) -> fdo::Result<()> {
        let offset_secs = offset.as_micros() as f64 / 1_000_000.0;
        let _ = self
            .audio_tx
            .send(AudioAction::SeekRelative(offset_secs))
            .await;
        Ok(())
    }

    async fn set_position(&self, _track_id: TrackId, position: Time) -> fdo::Result<()> {
        let position_secs = position.as_micros() as f64 / 1_000_000.0;
        let _ = self.audio_tx.send(AudioAction::Seek(position_secs)).await;
        Ok(())
    }

    async fn open_uri(&self, _uri: String) -> fdo::Result<()> {
        // Not supported for now
        Ok(())
    }

    async fn playback_status(&self) -> fdo::Result<PlaybackStatus> {
        Ok(playback_status(self.state.read().await.now_playing.state))
    }

    async fn loop_status(&self) -> fdo::Result<LoopStatus> {
        Ok(LoopStatus::None)
    }

    async fn set_loop_status(&self, _loop_status: LoopStatus) -> Result<()> {
        Ok(())
    }

    async fn rate(&self) -> fdo::Result<PlaybackRate> {
        Ok(1.0)
    }

    async fn set_rate(&self, _rate: PlaybackRate) -> Result<()> {
        Ok(())
    }

    async fn shuffle(&self) -> fdo::Result<bool> {
        Ok(false)
    }

    async fn set_shuffle(&self, _shuffle: bool) -> Result<()> {
        Ok(())
    }

    async fn metadata(&self) -> fdo::Result<Metadata> {
        Ok(build_metadata(&*self.state.read().await))
    }

    async fn volume(&self) -> fdo::Result<Volume> {
        Ok(f64::from(self.state.read().await.volume) / 100.0)
    }

    async fn set_volume(&self, volume: Volume) -> Result<()> {
        let volume_int = (volume * 100.0).round() as i32;
        let _ = self.audio_tx.send(AudioAction::SetVolume(volume_int)).await;
        Ok(())
    }

    async fn position(&self) -> fdo::Result<Time> {
        Ok(Time::from_micros(
            (self.state.read().await.now_playing.position * 1_000_000.0) as i64,
        ))
    }

    async fn minimum_rate(&self) -> fdo::Result<PlaybackRate> {
        Ok(1.0)
    }

    async fn maximum_rate(&self) -> fdo::Result<PlaybackRate> {
        Ok(1.0)
    }

    async fn can_go_next(&self) -> fdo::Result<bool> {
        Ok(can_go_next(&*self.state.read().await))
    }

    async fn can_go_previous(&self) -> fdo::Result<bool> {
        Ok(can_go_previous(&*self.state.read().await))
    }

    async fn can_play(&self) -> fdo::Result<bool> {
        let state = self.state.read().await;
        Ok(!state.queue.is_empty())
    }

    async fn can_pause(&self) -> fdo::Result<bool> {
        Ok(true)
    }

    async fn can_seek(&self) -> fdo::Result<bool> {
        Ok(true)
    }

    async fn can_control(&self) -> fdo::Result<bool> {
        Ok(true)
    }
}

/// Start the MPRIS server
pub async fn start_mpris_server(
    state: SharedState,
    audio_tx: mpsc::Sender<AudioAction>,
) -> Result<Server<MprisPlayer>> {
    info!("Starting MPRIS2 server");

    let player = MprisPlayer::new(state, audio_tx);
    let server = Server::new(PLAYER_NAME, player).await?;

    info!(
        "MPRIS2 server started as org.mpris.MediaPlayer2.{}",
        PLAYER_NAME
    );
    Ok(server)
}

/// Tell other programs what has changed since `last`
pub async fn update_mpris_properties(
    server: &Server<MprisPlayer>,
    state: &SharedState,
    last: &mut Option<MprisSnapshot>,
) -> Result<()> {
    let (snapshot, metadata) = {
        let state = state.read().await;
        let snapshot = MprisSnapshot::new(&state);
        if last.as_ref() == Some(&snapshot) {
            return Ok(());
        }
        (snapshot, build_metadata(&state))
    };

    let mut properties = vec![
        Property::PlaybackStatus(playback_status(snapshot.status)),
        Property::CanGoNext(snapshot.can_go_next),
        Property::CanGoPrevious(snapshot.can_go_previous),
        Property::Volume(f64::from(snapshot.volume) / 100.0),
    ];
    if last.as_ref().map(|l| &l.song) != Some(&snapshot.song) {
        properties.push(Property::Metadata(metadata));
    }
    server.properties_changed(properties).await?;
    *last = Some(snapshot);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cover_url_is_stable_and_keeps_the_server_path() {
        let mut config = Config::new();
        config.base_url = "https://example.com/navidrome/".into();
        config.username = "user".into();
        config.password = "password".into();
        let url = build_cover_art_url(&config, "al-1").unwrap();
        assert!(url.starts_with("https://example.com/navidrome/rest/getCoverArt?"));
        assert_eq!(build_cover_art_url(&config, "al-1").unwrap(), url);
        assert_ne!(build_cover_art_url(&config, "al-2").unwrap(), url);
    }
}
