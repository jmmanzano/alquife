//! Second window: library, radios, server and sound output.

use eframe::egui::{self, Ui};
use tokio::sync::mpsc::UnboundedSender;

use crate::app::{AppState, Collection, SharedState, UserAction};
use crate::config::Config;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab { Artists, Playlists, Radio, Server, Output }

pub struct Library {
    pub open: bool,
    /// Part of a playlist row left over from the mouse wheel
    pub wheel_rest: f32,
    tab: Tab,
    filter: String,
    base_url: String,
    username: String,
    password: String,
    outputs: Vec<crate::audio::AudioSink>,
}

impl Library {
    pub fn new(config: &Config) -> Self {
        let configured = config.is_configured();
        Self {
            // Without a server there is nothing to play: ask for it first
            open: !configured,
            wheel_rest: 0.0,
            tab: if configured { Tab::Artists } else { Tab::Server },
            filter: String::new(),
            base_url: config.base_url.clone(),
            username: config.username.clone(),
            password: config.password.clone(),
            outputs: Vec::new(),
        }
    }

    pub fn show(&mut self, ctx: &egui::Context, state: &SharedState, actions: &UnboundedSender<UserAction>) {
        if !self.open { return; }
        let builder = egui::ViewportBuilder::default()
            .with_title("Alquife - Library")
            .with_app_id("alquife-gui")
            .with_inner_size([460.0, 560.0]);
        ctx.show_viewport_immediate(egui::ViewportId::from_hash_of("library"), builder, |ui, _| {
            if ui.input(|i| i.viewport().close_requested()) { self.open = false; }
            egui::CentralPanel::default().show(ui, |ui| self.contents(ui, state, actions));
        });
    }

    fn contents(&mut self, ui: &mut Ui, state: &SharedState, actions: &UnboundedSender<UserAction>) {
        let send = |action| { let _ = actions.send(action); };
        ui.horizontal(|ui| {
            for (tab, name) in [(Tab::Artists, "Artists"), (Tab::Playlists, "Playlists"), (Tab::Radio, "Radio"), (Tab::Server, "Server"), (Tab::Output, "Sound output")] {
                if ui.selectable_label(self.tab == tab, name).clicked() {
                    self.tab = tab;
                    if tab == Tab::Output { self.outputs = crate::audio::list_sinks(); }
                }
            }
        });
        ui.separator();
        // This window can wait for the engine, which never holds the state for long
        let state = state.blocking_read();
        if let Some(notification) = &state.notification {
            let color = if notification.is_error { ui.visuals().error_fg_color } else { ui.visuals().text_color() };
            egui::Panel::bottom("notification").show(ui, |ui| ui.colored_label(color, &notification.message));
        }
        match self.tab {
            Tab::Artists | Tab::Playlists | Tab::Radio => {
                ui.horizontal(|ui| {
                    ui.label("Search");
                    ui.text_edit_singleline(&mut self.filter);
                    if ui.button("Refresh").clicked() { send(UserAction::RefreshLibrary); }
                });
                if !state.connected { ui.colored_label(ui.visuals().warn_fg_color, "The server is not connected"); }
                let filter = self.filter.to_lowercase();
                egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| match self.tab {
                    Tab::Artists => artists(ui, &state, &filter, &send),
                    Tab::Playlists => for playlist in state.playlists.playlists.iter().filter(|p| matches(&p.name, &filter)) {
                        collection(ui, &playlist.name, Collection::Playlist(playlist.id.clone()), &send);
                    },
                    _ => for station in state.radio.stations.iter().filter(|s| matches(&s.name, &filter)) {
                        ui.horizontal(|ui| {
                            if ui.small_button("Play").clicked() { send(UserAction::PlayRadio(station.clone())); }
                            ui.label(&station.name);
                        });
                    },
                });
            }
            Tab::Server => self.server(ui, &state, &send),
            Tab::Output => {
                let current = state.config.audio_output_device.as_deref();
                if ui.radio(current.is_none(), "System default").clicked() { send(UserAction::SetAudioOutput(None)); }
                for output in &self.outputs {
                    if ui.radio(current == Some(output.name.as_str()), &output.description).clicked() {
                        send(UserAction::SetAudioOutput(Some(output.name.clone())));
                    }
                }
            }
        }
    }

    fn server(&mut self, ui: &mut Ui, state: &AppState, send: &impl Fn(UserAction)) {
        egui::Grid::new("server").num_columns(2).show(ui, |ui| {
            ui.label("Address");
            ui.text_edit_singleline(&mut self.base_url);
            ui.end_row();
            ui.label("User");
            ui.text_edit_singleline(&mut self.username);
            ui.end_row();
            ui.label("Password");
            ui.add(egui::TextEdit::singleline(&mut self.password).password(true));
            ui.end_row();
        });
        if ui.button("Save and connect").clicked() {
            send(UserAction::SaveServer {
                base_url: self.base_url.trim().to_string(),
                username: self.username.trim().to_string(),
                password: self.password.clone(),
            });
        }
        match &state.server_state.status {
            Some(status) => { ui.label(status); }
            None => { ui.label(if state.connected { "Connected" } else { "Not connected" }); }
        }
    }
}

fn matches(name: &str, filter: &str) -> bool {
    filter.is_empty() || name.to_lowercase().contains(filter)
}

fn collection(ui: &mut Ui, name: &str, collection: Collection, send: &impl Fn(UserAction)) {
    ui.horizontal(|ui| {
        for (label, play) in [("Play", true), ("Add", false)] {
            if ui.small_button(label).clicked() {
                send(UserAction::OpenCollection { collection: collection.clone(), name: name.to_string(), play });
            }
        }
        ui.label(name);
    });
}

fn artists(ui: &mut Ui, state: &AppState, filter: &str, send: &impl Fn(UserAction)) {
    for artist in state.artists.artists.iter().filter(|a| matches(&a.name, filter)) {
        let header = egui::CollapsingHeader::new(&artist.name).id_salt(&artist.id).show(ui, |ui| {
            collection(ui, "All albums", Collection::Artist(artist.id.clone()), send);
            match state.artists.albums_cache.get(&artist.id) {
                Some(albums) => {
                    let mut albums: Vec<_> = albums.iter().collect();
                    albums.sort_by_key(|album| (album.year.is_none(), album.year));
                    for album in albums {
                        let name = album.year.map_or(album.name.clone(), |year| format!("{} ({year})", album.name));
                        collection(ui, &name, Collection::Album(album.id.clone()), send);
                    }
                }
                None => { ui.weak("Loading…"); }
            }
        });
        if header.header_response.clicked() && !state.artists.albums_cache.contains_key(&artist.id) {
            send(UserAction::LoadAlbums { artist_id: artist.id.clone(), name: artist.name.clone() });
        }
    }
}
