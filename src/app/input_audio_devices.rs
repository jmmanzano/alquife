use crossterm::event::{self, KeyCode};

use crate::audio::list_sinks;
use crate::app::state::AudioOutputMode;
use crate::error::Error;

use super::*;

impl App {
    /// Handle audio devices page keys
    pub(super) async fn handle_audio_devices_key(&mut self, key: event::KeyEvent) -> Result<(), Error> {
        let mut sink_to_apply: Option<Option<String>> = None; // None = system default

        {
            let mut state = self.state.write().await;
            let ads = &mut state.audio_devices_state;

            match key.code {
                // Switch focus between mode pane and device list
                KeyCode::Tab | KeyCode::Right => {
                    if ads.focus == 0 {
                        ads.focus = 1;
                        ads.selected_index = 0;
                        ads.scroll_offset = 0;
                    } else {
                        ads.focus = 0;
                    }
                }
                KeyCode::Left => {
                    if ads.focus == 1 {
                        ads.focus = 0;
                    }
                }

                KeyCode::Up | KeyCode::Char('k') => {
                    if ads.focus == 0 {
                        ads.mode = match ads.mode {
                            AudioOutputMode::All => AudioOutputMode::Bluetooth,
                            AudioOutputMode::Bluetooth => AudioOutputMode::Standard,
                            AudioOutputMode::Standard => AudioOutputMode::All,
                        };
                        ads.selected_index = 0;
                        ads.scroll_offset = 0;
                    } else if ads.selected_index > 0 {
                        ads.selected_index -= 1;
                        if ads.selected_index < ads.scroll_offset {
                            ads.scroll_offset = ads.selected_index;
                        }
                    }
                }

                KeyCode::Down | KeyCode::Char('j') => {
                    if ads.focus == 0 {
                        ads.mode = match ads.mode {
                            AudioOutputMode::All => AudioOutputMode::Standard,
                            AudioOutputMode::Standard => AudioOutputMode::Bluetooth,
                            AudioOutputMode::Bluetooth => AudioOutputMode::All,
                        };
                        ads.selected_index = 0;
                        ads.scroll_offset = 0;
                    } else {
                        let count = ads.filtered_sinks().len();
                        if count > 0 && ads.selected_index < count - 1 {
                            ads.selected_index += 1;
                            if ads.selected_index >= ads.scroll_offset + 10 {
                                ads.scroll_offset = ads.selected_index.saturating_sub(9);
                            }
                        }
                    }
                }

                // Confirm device selection
                KeyCode::Enter => {
                    if ads.focus == 1 {
                        let filtered: Vec<String> = ads
                            .filtered_sinks()
                            .into_iter()
                            .map(|s| s.name.clone())
                            .collect();
                        if let Some(name) = filtered.get(ads.selected_index) {
                            sink_to_apply = Some(Some(name.clone()));
                        }
                    } else {
                        ads.focus = 1;
                        ads.selected_index = 0;
                        ads.scroll_offset = 0;
                    }
                }

                // Reset to system default
                KeyCode::Backspace | KeyCode::Delete => {
                    if ads.focus == 1 {
                        sink_to_apply = Some(None);
                    }
                }

                // Refresh sink list
                KeyCode::Char('r') => {
                    let new_sinks = list_sinks();
                    let count = new_sinks.len();
                    ads.all_sinks = new_sinks;
                    ads.selected_index = 0;
                    ads.scroll_offset = 0;
                    state.notify(format!("Found {} audio sinks", count));
                }

                _ => {}
            }
        }

        if let Some(new_sink) = sink_to_apply {
            self.apply_audio_sink(new_sink).await;
        }

        Ok(())
    }

    /// Apply an audio sink change: update config and route the active stream.
    pub(super) async fn apply_audio_sink(&mut self, sink_name: Option<String>) {
        let label = sink_name.as_deref().unwrap_or("System default").to_string();

        // Save to config
        {
            let mut state = self.state.write().await;
            state.config.audio_output_device = sink_name.clone();
            if let Err(e) = state.config.save() {
                state.notify_error(format!("Failed to save config: {}", e));
                return;
            }
        }

        // Streams opened from now on go to this sink. Other applications are not affected.
        #[cfg(target_os = "linux")]
        crate::audio::set_stream_target(sink_name.as_deref());

        let playing_radio = self.state.read().await.playing_radio;
        let result = self.ffmpeg.switch_device(sink_name, playing_radio);
        let mut state = self.state.write().await;
        match result {
            Ok(()) => state.notify(format!("Audio output: {}", label)),
            Err(e) => {
                state.now_playing.state = PlaybackState::Stopped;
                state.notify_error(format!("Audio error: {}", e));
            }
        }
    }
}
