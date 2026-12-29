//! Second window: library, radios, server and sound output. It imitates the media library
//! of Winamp 2.9, which every skin can decorate with gen.bmp and genex.bmp.

use std::collections::HashSet;

use eframe::egui::{self, vec2, Align2, Id, Key, Sense, Ui};
use tokio::sync::mpsc::UnboundedSender;

use super::controls::{TitleButton, color, font, Look, Pane, ROW_HEIGHT, SCROLL_WIDTH};
use super::layout::{PANEL_HEIGHT, PANEL_WIDTH};
use super::sprites::Canvas;
use crate::app::{AppState, Collection, ConfigChange, SharedState, UserAction};
use crate::config::Config;
use crate::subsonic::models::InternetRadioStation;

const TITLE: &str = "Alquife Library";
/// Size of the window the first time, in skin pixels
const DEFAULT_SIZE: (u32, u32) = (340, 240);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab { Artists, Playlists, Radio, Internet, Server, Output }

impl Tab {
    const ALL: [(Tab, &'static str); 6] = [
        (Tab::Artists, "Artists"), (Tab::Playlists, "Playlists"), (Tab::Radio, "Radio"),
        (Tab::Internet, "Internet radio"),
        (Tab::Server, "Server"), (Tab::Output, "Sound output"),
    ];
}

pub struct Library {
    pub open: bool,
    /// Current size and the one to open the window with, in skin pixels
    size: (u32, u32),
    initial_size: (u32, u32),
    tab: Tab,
    filter: String,
    /// Name, country and genre to search in Radio Browser
    radio_search: [String; 3],
    radio_searched: bool,
    first_row: usize,
    /// Part of a row left over from the mouse wheel
    wheel_rest: f32,
    selected: Option<String>,
    expanded: HashSet<String>,
    base_url: String,
    username: String,
    password: String,
    /// The minimize button has been pressed
    minimize: bool,
    outputs: Vec<crate::audio::AudioSink>,
}

/// What a row of the list does
#[derive(Clone)]
enum Target {
    Collection(Collection),
    Radio(InternetRadioStation),
    Output(Option<String>),
    Nothing,
}

struct Row {
    id: String,
    name: String,
    /// Text at the right end
    detail: String,
    indent: u32,
    /// Whether it is open, in rows that contain others
    expanded: Option<bool>,
    /// Drawn with the color of the current song
    current: bool,
    target: Target,
}

impl Row {
    fn new(id: String, name: &str, target: Target) -> Self {
        Self { id, name: name.to_string(), detail: String::new(), indent: 0, expanded: None, current: false, target }
    }
}

pub fn library_viewport() -> egui::ViewportId {
    egui::ViewportId::from_hash_of("library")
}

impl Library {
    pub fn new(config: &Config) -> Self {
        let configured = config.is_configured();
        Self {
            // Without a server there is nothing to play: ask for it first
            open: !configured,
            size: DEFAULT_SIZE,
            initial_size: DEFAULT_SIZE,
            tab: if configured { Tab::Artists } else { Tab::Server },
            filter: String::new(),
            radio_search: Default::default(),
            radio_searched: false,
            first_row: 0,
            wheel_rest: 0.0,
            selected: None,
            expanded: HashSet::new(),
            base_url: config.base_url.clone(),
            username: config.username.clone(),
            password: config.password.clone(),
            minimize: false,
            outputs: Vec::new(),
        }
    }

    /// The main window has been opened again and this one with it: keep its size
    pub fn reopened(&mut self) {
        self.initial_size = self.size;
    }

    /// Returns whether its minimize button has been pressed
    pub fn show(&mut self, ctx: &egui::Context, state: &SharedState, actions: &UnboundedSender<UserAction>, look: Look) -> bool {
        if !self.open { return false; }
        let points = |(width, height): (u32, u32)| vec2(width as f32, height as f32) * look.unit;
        let builder = egui::ViewportBuilder::default()
            .with_title("Alquife - Library")
            .with_app_id("alquife-gui")
            .with_decorations(false)
            .with_min_inner_size(points((PANEL_WIDTH, PANEL_HEIGHT)))
            .with_inner_size(points(self.initial_size));
        ctx.show_viewport_immediate(library_viewport(), builder, |ui, _| {
            if ui.input(|i| i.viewport().close_requested()) { self.open = false; }
            self.window(ui, state, actions, look);
        });
        // Open it the next time as it was left
        if !self.open { self.initial_size = self.size; }
        std::mem::take(&mut self.minimize)
    }

    fn window(&mut self, ui: &mut Ui, state: &SharedState, actions: &UnboundedSender<UserAction>, look: Look) {
        let area = ui.max_rect();
        let canvas = Canvas { origin: area.min, unit: look.unit };
        let pixels = |points: f32| (points / look.unit + 0.01).floor() as u32;
        self.size = (pixels(area.width()).max(PANEL_WIDTH), pixels(area.height()).max(PANEL_HEIGHT));
        let pane = Pane { canvas, look, colors: &look.skin.window };
        match pane.window(ui, "library", TITLE, self.size) {
            Some(TitleButton::Close) => self.open = false,
            Some(TitleButton::Minimize) => self.minimize = true,
            None => {}
        }
        self.sections(ui, pane);
        let send = |action| { let _ = actions.send(action); };
        // This window can wait for the engine, which never holds the state for long
        let state = state.blocking_read();
        if self.tab == Tab::Server {
            self.server(ui, pane, &state, &send);
        } else {
            self.browser(ui, pane, &state, &send);
        }
    }

    /// List of sections, at the left
    fn sections(&mut self, ui: &mut Ui, pane: Pane) {
        let height = self.size.1 - 20 - 14 - 6;
        pane.sunken(ui, (13, 23, 72, height));
        for (i, (tab, name)) in Tab::ALL.into_iter().enumerate() {
            let area = pane.canvas.rect(14, 25 + i as u32 * ROW_HEIGHT, 70, ROW_HEIGHT);
            let response = ui.interact(area, Id::unique(("section", i)), Sense::click());
            pane.row_text(ui, area, name, "", 0, self.tab == tab, false);
            if response.clicked() && self.tab != tab {
                self.tab = tab;
                self.first_row = 0;
                self.selected = None;
                if tab == Tab::Output { self.outputs = crate::audio::list_sinks(); }
            }
        }
    }

    fn rows(&self, state: &AppState) -> Vec<Row> {
        let filter = self.filter.to_lowercase();
        let matches = |name: &str| filter.is_empty() || name.to_lowercase().contains(&filter);
        match self.tab {
            Tab::Artists => {
                let mut rows = Vec::new();
                for artist in state.artists.artists.iter().filter(|artist| matches(&artist.name)) {
                    let expanded = self.expanded.contains(&artist.id);
                    let target = Target::Collection(Collection::Artist(artist.id.clone()));
                    rows.push(Row { expanded: Some(expanded), ..Row::new(format!("artist {}", artist.id), &artist.name, target) });
                    if !expanded { continue; }
                    let Some(albums) = state.artists.albums_cache.get(&artist.id) else {
                        rows.push(Row { indent: 1, ..Row::new(format!("loading {}", artist.id), "Loading...", Target::Nothing) });
                        continue;
                    };
                    let mut albums: Vec<_> = albums.iter().collect();
                    albums.sort_by_key(|album| (album.year.is_none(), album.year));
                    rows.extend(albums.into_iter().map(|album| Row {
                        indent: 1,
                        detail: album.year.map(|year| year.to_string()).unwrap_or_default(),
                        ..Row::new(format!("album {}", album.id), &album.name, Target::Collection(Collection::Album(album.id.clone())))
                    }));
                }
                rows
            }
            Tab::Playlists => state.playlists.playlists.iter().filter(|playlist| matches(&playlist.name))
                .map(|playlist| Row::new(playlist.id.clone(), &playlist.name, Target::Collection(Collection::Playlist(playlist.id.clone())))).collect(),
            Tab::Radio => state.radio.stations.iter().filter(|station| matches(&station.name))
                .map(|station| Row::new(station.id.clone(), &station.name, Target::Radio(station.clone()))).collect(),
            Tab::Internet => state.radio.browser_stations.iter()
                .map(|station| Row::new(station.id.clone(), station.name.trim(), Target::Radio(station.clone()))).collect(),
            Tab::Output => {
                let current = state.config.audio_output_device.as_deref();
                let system = Row { current: current.is_none(), ..Row::new(String::new(), "System default", Target::Output(None)) };
                std::iter::once(system).chain(self.outputs.iter().filter(|output| matches(&output.description)).map(|output| Row {
                    current: current == Some(output.name.as_str()),
                    ..Row::new(output.name.clone(), &output.description, Target::Output(Some(output.name.clone())))
                })).collect()
            }
            Tab::Server => Vec::new(),
        }
    }

    /// Search box, list and buttons
    fn browser(&mut self, ui: &mut Ui, pane: Pane, state: &AppState, send: &impl Fn(UserAction)) {
        let (width, height) = self.size;
        let (x, right) = (89, width - 11);
        let bottom = height - 14 - 3;
        let mut header = 40;
        if self.tab == Tab::Internet {
            header += 17;
            if !self.radio_search(ui, pane, state, send) { return; }
        } else {
            pane.label(ui, (x, 23, 34, 14), "Search:");
            let before = self.filter.clone();
            pane.field(ui, "library search", (x + 36, 23, right - x - 36, 14), &mut self.filter, false);
            if self.filter != before { self.first_row = 0; }
        }

        let rows = self.rows(state);
        let (list_top, list_bottom) = (header + 12, bottom - 19);
        let list_width = right - x - SCROLL_WIDTH;
        pane.header(ui, (x, header, right - x, 12), match self.tab {
            Tab::Artists => "Artist / album",
            Tab::Playlists => "Playlist",
            Tab::Radio | Tab::Internet => "Station",
            _ => "Device",
        }, if self.tab == Tab::Artists { "Year" } else { "" });
        pane.sunken(ui, (x, list_top, list_width, list_bottom - list_top));
        let visible = ((list_bottom - list_top - 2) / ROW_HEIGHT) as usize;
        let last_first = rows.len().saturating_sub(visible);

        let mut chosen = None;
        self.keyboard(ui, &rows, visible, &mut chosen);
        if ui.rect_contains_pointer(pane.canvas.rect(x, list_top, right - x, list_bottom - list_top)) {
            // Small movements of a touchpad add up until they make a whole row
            self.wheel_rest += ui.input(|i| i.smooth_scroll_delta.y) / (ROW_HEIGHT as f32 * pane.canvas.unit);
            let whole = self.wheel_rest.trunc();
            self.wheel_rest -= whole;
            self.first_row = (self.first_row as f32 - whole).max(0.0) as usize;
        }
        self.first_row = self.first_row.min(last_first);
        for (line, row) in rows.iter().skip(self.first_row).take(visible).enumerate() {
            let area = pane.canvas.rect(x + 1, list_top + 1 + line as u32 * ROW_HEIGHT, list_width - 2, ROW_HEIGHT);
            // The identifier follows the row, not the line: a double click needs the same row twice
            let response = ui.interact(area, Id::unique(("library row", &row.id)), Sense::click());
            let selected = self.selected.as_ref() == Some(&row.id);
            let indent = if row.expanded.is_some() { 9 } else { row.indent * 16 };
            pane.row_text(ui, area, &row.name, &row.detail, indent, selected, row.current);
            if let Some(open) = row.expanded { pane.arrow(ui, area, open, selected); }
            if response.clicked() {
                self.selected = Some(row.id.clone());
                if row.expanded.is_some() && !response.double_clicked() { self.toggle(row, state, send); }
            }
            if response.double_clicked() { chosen = Some(row.target.clone()); }
        }
        if rows.is_empty() {
            let message = match self.tab {
                Tab::Internet if state.radio.browser_loading => "Searching...",
                Tab::Internet if !self.radio_searched => "Press Search to find stations",
                Tab::Internet => "Nothing found",
                _ if !state.connected => "The server is not connected",
                _ => "Nothing found",
            };
            let center = pane.canvas.rect(x, list_top, list_width, list_bottom - list_top).center();
            ui.painter().text(center, Align2::CENTER_CENTER, message, font(pane.canvas), color(pane.colors.item_text));
        }
        pane.scroll_bar(ui, "library", (right - SCROLL_WIDTH, list_top, list_bottom - list_top), &mut self.first_row, last_first);

        let target = rows.iter().find(|row| Some(&row.id) == self.selected.as_ref()).map(|row| row.target.clone());
        let mut at = x;
        let mut button = |ui: &mut Ui, name: &str, width: u32, enabled: bool| {
            let clicked = pane.button(ui, (at, bottom - 15), width, name, enabled);
            at += width + 3;
            clicked
        };
        if self.tab == Tab::Output {
            if button(ui, "Use", 47, target.is_some()) { chosen = target; }
            if button(ui, "Refresh", 47, true) { self.outputs = crate::audio::list_sinks(); }
        } else {
            let playable = target.filter(|target| !matches!(target, Target::Nothing));
            if button(ui, "Play", 47, playable.is_some()) { chosen = playable.clone(); }
            match (self.tab, playable) {
                (Tab::Radio, _) => {}
                (Tab::Internet, station) => if button(ui, "Add to server", 70, station.is_some()) {
                    if let Some(Target::Radio(station)) = station { send(UserAction::AddRadio(station)); }
                },
                (_, target) => if button(ui, "Add", 47, target.is_some()) {
                    if let Some(Target::Collection(collection)) = target { open(&rows, &self.selected, collection, false, send); }
                },
            }
            if self.tab != Tab::Internet && button(ui, "Refresh", 47, true) { send(UserAction::RefreshLibrary); }
        }
        if let Some(notification) = &state.notification {
            pane.label(ui, (at + 2, bottom - 15, right.saturating_sub(at + 2), 15), &notification.message);
        }

        match chosen {
            Some(Target::Collection(collection)) => open(&rows, &self.selected, collection, true, send),
            Some(Target::Radio(station)) => send(UserAction::PlayRadio(station)),
            Some(Target::Output(output)) => send(UserAction::SetAudioOutput(output)),
            Some(Target::Nothing) | None => {}
        }
    }

    /// Filters for Radio Browser. Returns whether the user allows it to be used.
    fn radio_search(&mut self, ui: &mut Ui, pane: Pane, state: &AppState, send: &impl Fn(UserAction)) -> bool {
        let (x, right) = (89, self.size.0 - 11);
        if !state.config.radio_browser_enabled {
            pane.label(ui, (x, 23, right - x, 14), "Search stations all over the world in radio-browser.info?");
            if pane.button(ui, (x, 41), 60, "Turn on", true) {
                send(UserAction::ChangeConfig(ConfigChange::RadioBrowser(true)));
                self.search_radio(send);
            }
            return false;
        }
        let half = (right - x) / 2;
        let areas = [
            ("Name:", 36, (x, 23, right - x - 50)),
            ("Country:", 40, (x, 40, half - 2)),
            ("Genre:", 30, (x + half + 2, 40, right - x - half - 2)),
        ];
        let mut search = false;
        for ((name, label, (x, y, width)), value) in areas.into_iter().zip(&mut self.radio_search) {
            pane.label(ui, (x, y, label, 14), name);
            let response = pane.field(ui, name, (x + label, y, width - label, 14), value, false);
            search |= response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        }
        search |= pane.button(ui, (right - 47, 22), 47, "Search", true);
        if search { self.search_radio(send); }
        true
    }

    fn search_radio(&mut self, send: &impl Fn(UserAction)) {
        self.first_row = 0;
        self.selected = None;
        self.radio_searched = true;
        let [name, country, genre] = self.radio_search.clone();
        send(UserAction::SearchRadio { name, country, genre });
    }

    fn toggle(&mut self, row: &Row, state: &AppState, send: &impl Fn(UserAction)) {
        let Target::Collection(Collection::Artist(id)) = &row.target else { return };
        if self.expanded.remove(id) { return; }
        self.expanded.insert(id.clone());
        if !state.artists.albums_cache.contains_key(id) {
            send(UserAction::LoadAlbums { artist_id: id.clone(), name: row.name.clone() });
        }
    }

    fn keyboard(&mut self, ui: &Ui, rows: &[Row], visible: usize, chosen: &mut Option<Target>) {
        if ui.ctx().egui_wants_keyboard_input() || rows.is_empty() { return; }
        let selected = rows.iter().position(|row| Some(&row.id) == self.selected.as_ref());
        let pressed = |key| ui.input(|i| i.key_pressed(key));
        let next = if pressed(Key::ArrowDown) {
            selected.map_or(0, |i| (i + 1).min(rows.len() - 1))
        } else if pressed(Key::ArrowUp) {
            selected.map_or(0, |i| i.saturating_sub(1))
        } else {
            if pressed(Key::Enter) { *chosen = selected.map(|i| rows[i].target.clone()); }
            return;
        };
        self.selected = Some(rows[next].id.clone());
        self.first_row = self.first_row.min(next).max((next + 1).saturating_sub(visible));
    }

    fn server(&mut self, ui: &mut Ui, pane: Pane, state: &AppState, send: &impl Fn(UserAction)) {
        let (x, right) = (89, self.size.0 - 11);
        pane.header(ui, (x, 23, right - x, 12), "Subsonic server", "");
        for (i, (name, value, hidden)) in [
            ("Address:", &mut self.base_url, false), ("User:", &mut self.username, false), ("Password:", &mut self.password, true),
        ].into_iter().enumerate() {
            let y = 40 + i as u32 * 17;
            pane.label(ui, (x, y, 42, 14), name);
            pane.field(ui, name, (x + 44, y, right - x - 44, 14), value, hidden);
        }
        if pane.button(ui, (x + 44, 92), 76, "Save and connect", true) {
            send(UserAction::SaveServer {
                base_url: self.base_url.trim().to_string(),
                username: self.username.trim().to_string(),
                password: self.password.clone(),
            });
        }
        let connection = if state.connected { "Connected" } else { "Not connected" };
        let status = state.server_state.status.as_deref().unwrap_or(connection);
        let area = pane.canvas.rect(x, 112, right - x, self.size.1 - 112 - 17);
        let text = ui.painter().layout(status.to_string(), font(pane.canvas), color(pane.colors.window_text), area.width());
        ui.painter().with_clip_rect(area).galley(area.min, text, color(pane.colors.window_text));
    }
}

fn open(rows: &[Row], selected: &Option<String>, collection: Collection, play: bool, send: &impl Fn(UserAction)) {
    let name = rows.iter().find(|row| Some(&row.id) == selected.as_ref()).map(|row| row.name.clone()).unwrap_or_default();
    send(UserAction::OpenCollection { collection, name, play });
}
