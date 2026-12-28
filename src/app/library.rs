//! Requests to the server that run in the background, so that the interface keeps
//! responding while the network is slow.
use std::time::Duration;

use tracing::{error, info, warn};

use crate::subsonic::models::Child;

use super::*;

/// Wait before previewing an album, so that moving through the list does not
/// request every album on the way.
const PREVIEW_DELAY: Duration = Duration::from_millis(150);

/// Work that has to continue in the main loop once the server has answered
pub(super) enum AppEvent {
    PlayAlbum { request: u64, name: String, songs: Vec<Child> },
    CacheSongs(Vec<Child>),
    /// Replace the queue and play it
    #[cfg(feature = "gui")]
    PlaySongs { request: u64, name: String, songs: Vec<Child> },
}

impl App {
    pub(super) async fn handle_app_events(&mut self) {
        while let Ok(event) = self.events_rx.try_recv() {
            match event {
                AppEvent::PlayAlbum { request, name, songs } => {
                    // Something else was played while the album was loading
                    if request != self.play_request { continue; }
                    {
                        let mut state = self.state.write().await;
                        state.notify(format!("Playing album: {} ({} songs)", name, songs.len()));
                        state.queue = songs.clone();
                        state.artists.songs = songs;
                        state.artists.selected_song = Some(0);
                        state.artists.focus = 1;
                    }
                    let _ = self.play_queue_position(0).await;
                }
                #[cfg(feature = "gui")]
                AppEvent::PlaySongs { request, name, songs } => {
                    if request != self.play_request { continue; }
                    {
                        let mut state = self.state.write().await;
                        state.notify(format!("Playing: {} ({} songs)", name, songs.len()));
                        state.queue = songs;
                    }
                    let _ = self.play_queue_position(0).await;
                }
                AppEvent::CacheSongs(songs) => self.cache_songs(songs, true).await,
            }
        }
    }

    /// Show the songs of an album in the right pane
    pub(super) fn preview_album(&self, state: &mut AppState, album_id: String) {
        let Some(client) = self.subsonic.clone() else { return };
        state.artists.preview_request += 1;
        let request = state.artists.preview_request;
        let shared = self.state.clone();
        tokio::spawn(async move {
            tokio::time::sleep(PREVIEW_DELAY).await;
            if shared.read().await.artists.preview_request != request { return; }
            let result = client.get_album(&album_id).await;
            let mut state = shared.write().await;
            if state.artists.preview_request != request { return; }
            match result {
                Ok((_, songs)) => {
                    state.artists.songs = songs;
                    state.artists.selected_song = Some(0);
                }
                Err(e) => state.notify_error(format!("Failed to load album: {}", e)),
            }
        });
    }

    /// Replace the queue with an album and play it
    pub(super) async fn play_album(&mut self, album_id: String, name: String) {
        let Some(client) = self.subsonic.clone() else { return };
        self.play_request += 1;
        let request = self.play_request;
        // A preview arriving later must not replace the songs
        self.state.write().await.artists.preview_request += 1;
        let (shared, events) = (self.state.clone(), self.events_tx.clone());
        tokio::spawn(async move {
            match client.get_album(&album_id).await {
                Ok((_, songs)) if songs.is_empty() => shared.write().await.notify_error("Album has no songs"),
                Ok((_, songs)) => { let _ = events.send(AppEvent::PlayAlbum { request, name, songs }); }
                Err(e) => shared.write().await.notify_error(format!("Failed to load album: {}", e)),
            }
        });
    }

    pub(super) fn download_album(&self, album_id: String) {
        let Some(client) = self.subsonic.clone() else { return };
        let (shared, events) = (self.state.clone(), self.events_tx.clone());
        tokio::spawn(async move {
            match client.get_album(&album_id).await {
                Ok((_, songs)) => { let _ = events.send(AppEvent::CacheSongs(songs)); }
                Err(e) => shared.write().await.notify_error(format!("Cannot load album: {}", e)),
            }
        });
    }

    /// Load the albums of an artist and unfold it in the tree
    pub(super) fn expand_artist(&self, artist_id: String, name: String) {
        let Some(client) = self.subsonic.clone() else { return };
        let shared = self.state.clone();
        tokio::spawn(async move {
            let result = client.get_artist(&artist_id).await;
            let mut state = shared.write().await;
            match result {
                Ok((_, albums)) => {
                    info!("Loaded {} albums for {}", albums.len(), name);
                    // The new rows push down whatever is selected below the artist
                    let selected = state.artists.selected_index
                        .and_then(|i| crate::ui::pages::artists::build_tree_items(&state).get(i).map(tree_item_id));
                    state.artists.albums_cache.insert(artist_id.clone(), albums);
                    state.artists.expanded.insert(artist_id);
                    if let Some(selected) = selected {
                        let index = crate::ui::pages::artists::build_tree_items(&state)
                            .iter().position(|item| tree_item_id(item) == selected);
                        if index.is_some() { state.artists.selected_index = index; }
                    }
                }
                Err(e) => state.notify_error(format!("Failed to load: {}", e)),
            }
        });
    }

    /// Add every song of an artist to the queue
    pub(super) fn enqueue_artist(&self, artist_id: String, name: String) {
        let Some(client) = self.subsonic.clone() else { return };
        let shared = self.state.clone();
        tokio::spawn(async move {
            let albums = match client.get_artist(&artist_id).await {
                Ok((_, albums)) => albums,
                Err(e) => {
                    shared.write().await.notify_error(format!("Failed to load artist: {}", e));
                    return;
                }
            };
            let mut songs = Vec::new();
            let mut failed = 0;
            for album in albums {
                match client.get_album(&album.id).await {
                    Ok((_, mut album_songs)) => songs.append(&mut album_songs),
                    Err(e) => { warn!("Could not load album '{}': {}", album.name, e); failed += 1; }
                }
            }
            let mut state = shared.write().await;
            let count = songs.len();
            state.queue.extend(songs);
            if failed > 0 {
                state.notify_error(format!("Added {} songs from {}; {} albums failed", count, name, failed));
            } else if count == 0 {
                state.notify_error(format!("No songs found for {}", name));
            } else {
                state.notify(format!("Added {} songs from {}", count, name));
            }
        });
    }

    pub(super) fn load_playlist(&self, playlist_id: String, name: String) {
        let Some(client) = self.subsonic.clone() else { return };
        let shared = self.state.clone();
        tokio::spawn(async move {
            let result = client.get_playlist(&playlist_id).await;
            let mut state = shared.write().await;
            // Another playlist was selected in the meantime
            let selected = state.playlists.selected_playlist
                .and_then(|i| state.playlists.playlists.get(i)).map(|p| p.id.as_str());
            if selected != Some(playlist_id.as_str()) { return; }
            match result {
                Ok((_, songs)) => {
                    state.notify(format!("Loaded playlist: {} ({} songs)", name, songs.len()));
                    state.playlists.selected_song = (!songs.is_empty()).then_some(0);
                    state.playlists.songs = songs;
                    state.playlists.focus = 1;
                }
                Err(e) => state.notify_error(format!("Failed to load playlist: {}", e)),
            }
        });
    }

    /// Load artists, playlists and radio stations in the background
    pub(super) fn spawn_library_load(&self, announce: bool) {
        let Some(client) = self.subsonic.clone() else { return };
        let shared = self.state.clone();
        tokio::spawn(async move {
            if load_library(&client, &shared).await && announce {
                shared.write().await.notify("Data refreshed");
            }
        });
    }
}

fn tree_item_id(item: &crate::ui::pages::artists::TreeItem) -> String {
    use crate::ui::pages::artists::TreeItem;
    match item {
        TreeItem::Artist { artist, .. } => format!("artist:{}", artist.id),
        TreeItem::Album { album } => format!("album:{}", album.id),
    }
}

/// Load the library into the state, unless the server changes meanwhile.
/// Returns whether everything could be loaded.
pub(super) async fn load_library(client: &SubsonicClient, shared: &SharedState) -> bool {
    let identity = |state: &AppState| (state.config.base_url.clone(), state.config.username.clone());
    let started_with = identity(&*shared.read().await);
    let (artists, playlists, stations) = tokio::join!(
        client.get_artists(), client.get_playlists(), client.get_internet_radio_stations(),
    );

    let mut state = shared.write().await;
    if identity(&state) != started_with { return false; }
    let mut failed = Vec::new();
    match artists {
        Ok(artists) => {
            info!("Loaded {} artists", artists.len());
            state.artists.artists = artists;
            let rows = crate::ui::pages::artists::build_tree_items(&state).len();
            state.artists.selected_index = (rows > 0)
                .then(|| state.artists.selected_index.unwrap_or(0).min(rows.saturating_sub(1)));
        }
        Err(e) => { error!("Failed to load artists: {}", e); failed.push("artists"); }
    }
    match playlists {
        Ok(playlists) => {
            info!("Loaded {} playlists", playlists.len());
            state.playlists.playlists = playlists;
        }
        Err(e) => { error!("Failed to load playlists: {}", e); failed.push("playlists"); }
    }
    match stations {
        Ok(stations) => {
            info!("Loaded {} radio stations", stations.len());
            state.radio.stations = stations;
            if !state.radio.browser_active {
                let last = state.radio.stations.len().checked_sub(1);
                state.radio.selected = last.map(|last| state.radio.selected.unwrap_or(0).min(last));
            }
        }
        Err(e) => { error!("Failed to load radio stations: {}", e); failed.push("radios"); }
    }
    if !failed.is_empty() {
        state.notify_for(
            format!("Could not load {}. Press Ctrl+R to retry", failed.join(", ")), true, Duration::from_secs(6),
        );
    }
    failed.is_empty()
}
