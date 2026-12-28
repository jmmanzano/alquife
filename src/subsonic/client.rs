//! Subsonic API client

use std::time::Duration;

use reqwest::Client;
use tracing::{debug, info};
use url::Url;

use super::auth::generate_auth_params;
use super::models::*;
use crate::error::SubsonicError;

/// Client name sent to Subsonic server
const CLIENT_NAME: &str = "alquife-rs";
/// API version we support
const API_VERSION: &str = "1.16.1";

/// Time allowed for requests that may return a lot of data. They run in the background.
const LIBRARY_TIMEOUT: Duration = Duration::from_secs(30);
/// Time allowed for the rest
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(5);

/// Subsonic API client
#[derive(Clone)]
pub struct SubsonicClient {
    /// Base URL of the Subsonic server
    base_url: Url,
    /// Username for authentication
    username: String,
    /// Password for authentication (stored for stream URLs)
    password: String,
    /// HTTP client
    http: Client,
}

impl SubsonicClient {
    /// Create a new Subsonic client
    pub fn new(base_url: &str, username: &str, password: &str) -> Result<Self, SubsonicError> {
        let mut base_url = Url::parse(base_url)?;
        // Without the final slash, `join` would drop the last part of the path
        if !base_url.path().ends_with('/') {
            let path = format!("{}/", base_url.path());
            base_url.set_path(&path);
        }

        let http = Client::builder()
            .user_agent(CLIENT_NAME)
            .timeout(DEFAULT_TIMEOUT)
            .build()
            .map_err(SubsonicError::Http)?;

        Ok(Self {
            base_url,
            username: username.to_string(),
            password: password.to_string(),
            http,
        })
    }

    /// Build URL with authentication parameters
    fn build_url(&self, endpoint: &str) -> Result<Url, SubsonicError> {
        let mut url = self.base_url.join(&format!("rest/{}", endpoint))?;

        let (salt, token) = generate_auth_params(&self.password);

        url.query_pairs_mut()
            .append_pair("u", &self.username)
            .append_pair("t", &token)
            .append_pair("s", &salt)
            .append_pair("v", API_VERSION)
            .append_pair("c", CLIENT_NAME)
            .append_pair("f", "json");

        Ok(url)
    }

    /// Retrieve album artwork using the same authentication as other API calls.
    pub async fn get_cover_art(&self, id: &str) -> Result<Vec<u8>, SubsonicError> {
        let mut url = self.build_url("getCoverArt")?;
        url.query_pairs_mut().append_pair("id", id).append_pair("size", "512");
        let response = self.http.get(url).timeout(std::time::Duration::from_secs(15))
            .send().await?.error_for_status()?;
        if response.content_length().is_some_and(|size| size > 8 * 1024 * 1024) {
            return Err(SubsonicError::Parse("Cover art is too large".into()));
        }
        let bytes = response.bytes().await?;
        if bytes.len() > 8 * 1024 * 1024 {
            return Err(SubsonicError::Parse("Cover art is too large".into()));
        }
        Ok(bytes.to_vec())
    }

    /// Make an API request and parse the response
    async fn request<T>(&self, endpoint: &str, timeout: Duration) -> Result<T, SubsonicError>
    where
        T: serde::de::DeserializeOwned,
    {
        let url = self.build_url(endpoint)?;
        debug!(
            "Requesting: {}",
            url.as_str().split('?').next().unwrap_or("")
        );

        let response = self.http.get(url).timeout(timeout).send().await?;
        let text = response.text().await?;

        let parsed: SubsonicResponse<T> = serde_json::from_str(&text)
            .map_err(|e| SubsonicError::Parse(format!("Failed to parse response: {}", e)))?;

        let inner = parsed.subsonic_response;

        if inner.status != "ok" {
            if let Some(error) = inner.error {
                return Err(SubsonicError::Api {
                    code: error.code,
                    message: error.message,
                });
            }
            return Err(SubsonicError::Api {
                code: 0,
                message: "Unknown error".to_string(),
            });
        }

        inner
            .data
            .ok_or_else(|| SubsonicError::Parse("Empty response data".to_string()))
    }

    /// Test connection to the server
    pub async fn ping(&self) -> Result<(), SubsonicError> {
        let url = self.build_url("ping")?;
        debug!("Pinging server");

        let response = self.http.get(url).send().await?;
        let text = response.text().await?;

        let parsed: SubsonicResponse<PingData> = serde_json::from_str(&text)
            .map_err(|e| SubsonicError::Parse(format!("Failed to parse ping response: {}", e)))?;

        if parsed.subsonic_response.status != "ok" {
            if let Some(error) = parsed.subsonic_response.error {
                return Err(SubsonicError::Api {
                    code: error.code,
                    message: error.message,
                });
            }
            return Err(SubsonicError::Parse("Server ping failed".into()));
        }

        info!("Server ping successful");
        Ok(())
    }

    /// Get all artists
    pub async fn get_artists(&self) -> Result<Vec<Artist>, SubsonicError> {
        let data: ArtistsData = self.request("getArtists", LIBRARY_TIMEOUT).await?;

        let artists: Vec<Artist> = data
            .artists
            .index
            .into_iter()
            .flat_map(|idx| idx.artist)
            .collect();

        debug!("Fetched {} artists", artists.len());
        Ok(artists)
    }

    /// Get artist details with albums
    pub async fn get_artist(&self, id: &str) -> Result<(Artist, Vec<Album>), SubsonicError> {
        let url = self.build_url(&format!("getArtist?id={}", id))?;
        debug!("Fetching artist: {}", id);

        let response = self.http.get(url).timeout(LIBRARY_TIMEOUT).send().await?;
        let text = response.text().await?;

        let parsed: SubsonicResponse<ArtistData> = serde_json::from_str(&text)
            .map_err(|e| SubsonicError::Parse(format!("Failed to parse artist response: {}", e)))?;

        if parsed.subsonic_response.status != "ok" {
            if let Some(error) = parsed.subsonic_response.error {
                return Err(SubsonicError::Api {
                    code: error.code,
                    message: error.message,
                });
            }
        }

        let detail = parsed
            .subsonic_response
            .data
            .ok_or_else(|| SubsonicError::Parse("Empty artist data".to_string()))?
            .artist;

        let artist = Artist {
            id: detail.id,
            name: detail.name.clone(),
            album_count: Some(detail.album.len() as i32),
            cover_art: None,
        };

        debug!(
            "Fetched artist {} with {} albums",
            detail.name,
            detail.album.len()
        );
        Ok((artist, detail.album))
    }

    /// Get album details with songs
    pub async fn get_album(&self, id: &str) -> Result<(Album, Vec<Child>), SubsonicError> {
        let url = self.build_url(&format!("getAlbum?id={}", id))?;
        debug!("Fetching album: {}", id);

        let response = self.http.get(url).timeout(LIBRARY_TIMEOUT).send().await?;
        let text = response.text().await?;

        let parsed: SubsonicResponse<AlbumData> = serde_json::from_str(&text)
            .map_err(|e| SubsonicError::Parse(format!("Failed to parse album response: {}", e)))?;

        if parsed.subsonic_response.status != "ok" {
            if let Some(error) = parsed.subsonic_response.error {
                return Err(SubsonicError::Api {
                    code: error.code,
                    message: error.message,
                });
            }
        }

        let detail = parsed
            .subsonic_response
            .data
            .ok_or_else(|| SubsonicError::Parse("Empty album data".to_string()))?
            .album;

        let album = Album {
            id: detail.id,
            name: detail.name.clone(),
            artist: detail.artist,
            artist_id: detail.artist_id,
            cover_art: None,
            song_count: Some(detail.song.len() as i32),
            duration: None,
            year: detail.year,
            genre: None,
        };

        debug!(
            "Fetched album {} with {} songs",
            detail.name,
            detail.song.len()
        );
        Ok((album, detail.song))
    }

    /// Get all playlists
    pub async fn get_playlists(&self) -> Result<Vec<Playlist>, SubsonicError> {
        let data: PlaylistsData = self.request("getPlaylists", LIBRARY_TIMEOUT).await?;
        let playlists = data.playlists.playlist;
        debug!("Fetched {} playlists", playlists.len());
        Ok(playlists)
    }

    /// Get playlist details with songs
    pub async fn get_playlist(&self, id: &str) -> Result<(Playlist, Vec<Child>), SubsonicError> {
        let url = self.build_url(&format!("getPlaylist?id={}", id))?;
        debug!("Fetching playlist: {}", id);

        let response = self.http.get(url).timeout(LIBRARY_TIMEOUT).send().await?;
        let text = response.text().await?;

        let parsed: SubsonicResponse<PlaylistData> = serde_json::from_str(&text).map_err(|e| {
            SubsonicError::Parse(format!("Failed to parse playlist response: {}", e))
        })?;

        if parsed.subsonic_response.status != "ok" {
            if let Some(error) = parsed.subsonic_response.error {
                return Err(SubsonicError::Api {
                    code: error.code,
                    message: error.message,
                });
            }
        }

        let detail = parsed
            .subsonic_response
            .data
            .ok_or_else(|| SubsonicError::Parse("Empty playlist data".to_string()))?
            .playlist;

        let playlist = Playlist {
            id: detail.id,
            name: detail.name.clone(),
            owner: detail.owner,
            song_count: detail.song_count,
            duration: detail.duration,
            cover_art: None,
            public: None,
            comment: None,
        };

        debug!(
            "Fetched playlist {} with {} songs",
            detail.name,
            detail.entry.len()
        );
        Ok((playlist, detail.entry))
    }

    /// Get similar songs for a given song ID
    pub async fn get_similar_songs(&self, id: &str, count: usize) -> Result<Vec<Child>, SubsonicError> {
        let data: SimilarSongsData = self
            .request(&format!("getSimilarSongs2?id={}&count={}", id, count), LIBRARY_TIMEOUT)
            .await?;
        Ok(data.similar_songs.song)
    }

    /// Set user rating for a song (0 clears rating, 1-5 sets rating)
    pub async fn set_rating(&self, id: &str, rating: u8) -> Result<(), SubsonicError> {
        let mut url = self.build_url("setRating")?;
        url.query_pairs_mut()
            .append_pair("id", id)
            .append_pair("rating", &rating.to_string());

        debug!("Setting rating {} for song {}", rating, id);

        let response = self.http.get(url).send().await?;
        let text = response.text().await?;

        let parsed: SubsonicResponse<PingData> = serde_json::from_str(&text).map_err(|e| {
            SubsonicError::Parse(format!("Failed to parse setRating response: {}", e))
        })?;

        if parsed.subsonic_response.status != "ok" {
            if let Some(error) = parsed.subsonic_response.error {
                return Err(SubsonicError::Api {
                    code: error.code,
                    message: error.message,
                });
            }
            return Err(SubsonicError::Api {
                code: 0,
                message: "Unknown error".to_string(),
            });
        }

        Ok(())
    }

    /// Get stream URL for a song
    ///
    /// Returns the full URL with authentication that can be passed to FFmpeg
    pub async fn get_internet_radio_stations(&self) -> Result<Vec<InternetRadioStation>, SubsonicError> {
        let data: InternetRadioStationsData = self.request("getInternetRadioStations", DEFAULT_TIMEOUT).await?;
        let stations = data.internet_radio_stations.internet_radio_station;
        debug!("Fetched {} internet radio stations", stations.len());
        Ok(stations)
    }

    pub fn get_stream_url(&self, song_id: &str) -> Result<String, SubsonicError> {
        let mut url = self.base_url.join("rest/stream")?;

        let (salt, token) = generate_auth_params(&self.password);

        url.query_pairs_mut()
            .append_pair("id", song_id)
            .append_pair("u", &self.username)
            .append_pair("t", &token)
            .append_pair("s", &salt)
            .append_pair("v", API_VERSION)
            .append_pair("c", CLIENT_NAME);

        Ok(url.to_string())
    }

    /// Create a new internet radio station
    ///
    /// # Arguments
    /// * `name` - The name of the radio station
    /// * `stream_url` - The stream URL (e.g., http://stream.example.com/radio)
    /// * `home_page_url` - Optional home page URL
    pub async fn create_internet_radio_station(
        &self,
        name: &str,
        stream_url: &str,
        home_page_url: Option<&str>,
    ) -> Result<(), SubsonicError> {
        tracing::info!("Creating radio station: name='{}', stream_url='{}', home_page_url={:?}", 
            name, stream_url, home_page_url);
        
        let mut url = self.base_url.join("rest/createInternetRadioStation")?;
        let (salt, token) = generate_auth_params(&self.password);

        url.query_pairs_mut()
            .append_pair("u", &self.username)
            .append_pair("t", &token)
            .append_pair("s", &salt)
            .append_pair("v", API_VERSION)
            .append_pair("c", CLIENT_NAME)
            .append_pair("f", "json")
            .append_pair("name", name)
            .append_pair("streamUrl", stream_url);

        // Always send homepageUrl parameter, even if empty, to allow clearing the field
        let home_page_value = home_page_url.unwrap_or("");
        tracing::debug!("Adding homepageUrl parameter: '{}'", home_page_value);
        url.query_pairs_mut().append_pair("homepageUrl", home_page_value);

        let response: SubsonicResponse<PingData> = self.http.post(url)
            .send()
            .await
            .map_err(|e| {
                let e = SubsonicError::from(e);
                tracing::error!("Failed to create radio station: {}", e);
                e
            })?
            .json()
            .await
            .map_err(|e| {
                let e = SubsonicError::from(e);
                tracing::error!("Failed to parse radio station response: {}", e);
                e
            })?;

        if response.subsonic_response.status != "ok" {
            if let Some(error) = response.subsonic_response.error {
                return Err(SubsonicError::Api { 
                    code: error.code, 
                    message: error.message 
                });
            }
            return Err(SubsonicError::Api { 
                code: -1, 
                message: "Unknown error".to_string() 
            });
        }

        tracing::info!("Created radio station successfully: name='{}'", name);
        
        Ok(())
    }

    /// Update an existing internet radio station
    ///
    /// # Arguments
    /// * `id` - The ID of the radio station to update
    /// * `name` - The new name of the radio station
    /// * `stream_url` - The new stream URL
    /// * `home_page_url` - Optional new home page URL
    pub async fn update_internet_radio_station(
        &self,
        id: &str,
        name: &str,
        stream_url: &str,
        home_page_url: Option<&str>,
    ) -> Result<(), SubsonicError> {
        tracing::info!("Updating radio station: id='{}', name='{}', stream_url='{}', home_page_url={:?}", 
            id, name, stream_url, home_page_url);
        
        let mut url = self.base_url.join("rest/updateInternetRadioStation")?;
        let (salt, token) = generate_auth_params(&self.password);

        url.query_pairs_mut()
            .append_pair("u", &self.username)
            .append_pair("t", &token)
            .append_pair("s", &salt)
            .append_pair("v", API_VERSION)
            .append_pair("c", CLIENT_NAME)
            .append_pair("f", "json")
            .append_pair("id", id)
            .append_pair("name", name)
            .append_pair("streamUrl", stream_url);

        // Always send homepageUrl parameter, even if empty, to allow clearing the field
        let home_page_value = home_page_url.unwrap_or("");
        tracing::debug!("Adding homepageUrl parameter: '{}'", home_page_value);
        url.query_pairs_mut().append_pair("homepageUrl", home_page_value);

        let response: SubsonicResponse<PingData> = self.http.post(url)
            .send()
            .await
            .map_err(|e| {
                let e = SubsonicError::from(e);
                tracing::error!("Failed to update radio station: {}", e);
                e
            })?
            .json()
            .await
            .map_err(|e| {
                let e = SubsonicError::from(e);
                tracing::error!("Failed to parse radio station response: {}", e);
                e
            })?;

        if response.subsonic_response.status != "ok" {
            if let Some(error) = response.subsonic_response.error {
                return Err(SubsonicError::Api { 
                    code: error.code, 
                    message: error.message 
                });
            }
            return Err(SubsonicError::Api { 
                code: -1, 
                message: "Unknown error".to_string() 
            });
        }

        tracing::info!("Updated radio station successfully: id='{}', name='{}'", id, name);
        
        Ok(())
    }

    /// Delete an internet radio station
    ///
    /// # Arguments
    /// * `id` - The ID of the radio station to delete
    pub async fn delete_internet_radio_station(
        &self,
        id: &str,
    ) -> Result<(), SubsonicError> {
        tracing::info!("Deleting radio station: id='{}'", id);
        
        let mut url = self.base_url.join("rest/deleteInternetRadioStation")?;
        let (salt, token) = generate_auth_params(&self.password);

        url.query_pairs_mut()
            .append_pair("u", &self.username)
            .append_pair("t", &token)
            .append_pair("s", &salt)
            .append_pair("v", API_VERSION)
            .append_pair("c", CLIENT_NAME)
            .append_pair("f", "json")
            .append_pair("id", id);

        self.http.post(url)
            .send()
            .await
            .map_err(|e| {
                let e = SubsonicError::from(e);
                tracing::error!("Failed to delete radio station: {}", e);
                e
            })?;

        tracing::info!("Deleted internet radio station: {}", id);
        Ok(())
    }


}

#[cfg(test)]
mod tests {
    use super::*;

    impl SubsonicClient {
        /// Parse song ID from a stream URL
        fn parse_song_id_from_url(url: &str) -> Option<String> {
            let parsed = Url::parse(url).ok()?;
            parsed
                .query_pairs()
                .find(|(k, _)| k == "id")
                .map(|(_, v)| v.to_string())
        }
    }

    #[test]
    fn server_path_is_kept_with_or_without_final_slash() {
        for (base, expected) in [
            ("https://example.com", "/rest/ping"),
            ("https://example.com/navidrome", "/navidrome/rest/ping"),
            ("https://example.com/navidrome/", "/navidrome/rest/ping"),
        ] {
            let client = SubsonicClient::new(base, "u", "p").unwrap();
            assert_eq!(client.build_url("ping").unwrap().path(), expected);
        }
    }

    #[tokio::test]
    async fn network_errors_do_not_show_the_credentials() {
        let client = SubsonicClient::new("http://127.0.0.1:1", "ana", "secret").unwrap();
        for error in [client.ping().await.unwrap_err(), client.get_album("1").await.unwrap_err()] {
            let text = format!("{error} {error:?}");
            assert!(!text.contains("t=") && !text.contains("ana"), "{text}");
        }
    }

    #[test]
    fn test_parse_song_id() {
        let url = "https://example.com/rest/stream?id=12345&u=user&t=token&s=salt&v=1.16.1&c=test";
        let id = SubsonicClient::parse_song_id_from_url(url);
        assert_eq!(id, Some("12345".to_string()));
    }

    #[test]
    fn test_parse_song_id_missing() {
        let url = "https://example.com/rest/stream?u=user";
        let id = SubsonicClient::parse_song_id_from_url(url);
        assert_eq!(id, None);
    }
}
