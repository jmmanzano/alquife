//! Second window: library, radios, server and sound output. It imitates the media library
//! of Winamp 2.9, which every skin can decorate with gen.bmp and genex.bmp.

use std::collections::HashSet;

use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Id, Key, Rect, Sense, Stroke, Ui, ViewportCommand};
use tokio::sync::mpsc::UnboundedSender;

use super::layout::{self, Blit, PANEL_HEIGHT, PANEL_WIDTH};
use super::skin::{Rgb, Sheet, Skin, WindowStyle};
use super::sprites::{Canvas, Sprites};
use crate::app::{AppState, Collection, SharedState, UserAction};
use crate::config::Config;
use crate::subsonic::models::InternetRadioStation;

const TITLE: &str = "Alquife Library";
/// Size of the window the first time, in skin pixels
const DEFAULT_SIZE: (u32, u32) = (340, 240);
const ROW_HEIGHT: u32 = 13;
const FONT_SIZE: f32 = 9.5;
const SCROLL_WIDTH: u32 = 14;
const HANDLE_HEIGHT: u32 = 28;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab { Artists, Playlists, Radio, Server, Output }

impl Tab {
    const ALL: [(Tab, &'static str); 5] = [
        (Tab::Artists, "Artists"), (Tab::Playlists, "Playlists"), (Tab::Radio, "Radio"),
        (Tab::Server, "Server"), (Tab::Output, "Sound output"),
    ];
}

/// The skin and the size of its pixels
#[derive(Clone, Copy)]
pub struct Look<'a> {
    pub sprites: &'a Sprites,
    pub skin: &'a Skin,
    pub unit: f32,
}

pub struct Library {
    pub open: bool,
    /// Current size and the one to open the window with, in skin pixels
    size: (u32, u32),
    initial_size: (u32, u32),
    tab: Tab,
    filter: String,
    first_row: usize,
    /// Part of a row left over from the mouse wheel
    wheel_rest: f32,
    selected: Option<String>,
    expanded: HashSet<String>,
    base_url: String,
    username: String,
    password: String,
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

fn color([r, g, b]: Rgb) -> Color32 {
    Color32::from_rgb(r, g, b)
}

/// Menus, tooltips and messages with the colors of the skin
pub fn style(colors: &WindowStyle) -> egui::Style {
    let mut style = egui::Style { visuals: egui::Visuals::dark(), ..Default::default() };
    let visuals = &mut style.visuals;
    let (window, text) = (color(colors.window_bg), color(colors.window_text));
    let border = Stroke::new(1.0, color(colors.divider));
    visuals.window_fill = window;
    visuals.panel_fill = window;
    visuals.window_stroke = border;
    visuals.extreme_bg_color = color(colors.item_bg);
    visuals.menu_corner_radius = egui::CornerRadius::ZERO;
    visuals.window_corner_radius = egui::CornerRadius::ZERO;
    visuals.selection.bg_fill = color(colors.selected_bg);
    visuals.selection.stroke = Stroke::new(1.0, color(colors.selected_text));
    visuals.text_cursor.stroke.color = color(colors.item_text);
    let widgets = &mut visuals.widgets;
    for (state, fill, text) in [
        (&mut widgets.noninteractive, window, text),
        (&mut widgets.inactive, window, text),
        (&mut widgets.hovered, color(colors.selected_bg), color(colors.selected_text)),
        (&mut widgets.active, color(colors.selected_bg), color(colors.selected_text)),
        (&mut widgets.open, window, text),
    ] {
        state.bg_fill = fill;
        state.weak_bg_fill = fill;
        state.fg_stroke = Stroke::new(1.0, text);
        state.bg_stroke = Stroke::NONE;
        state.corner_radius = egui::CornerRadius::ZERO;
        state.expansion = 0.0;
    }
    widgets.noninteractive.bg_stroke = border;
    style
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
            first_row: 0,
            wheel_rest: 0.0,
            selected: None,
            expanded: HashSet::new(),
            base_url: config.base_url.clone(),
            username: config.username.clone(),
            password: config.password.clone(),
            outputs: Vec::new(),
        }
    }

    /// The main window has been opened again and this one with it: keep its size
    pub fn reopened(&mut self) {
        self.initial_size = self.size;
    }

    pub fn show(&mut self, ctx: &egui::Context, state: &SharedState, actions: &UnboundedSender<UserAction>, look: Look) {
        if !self.open { return; }
        let points = |(width, height): (u32, u32)| vec2(width as f32, height as f32) * look.unit;
        let builder = egui::ViewportBuilder::default()
            .with_title("Alquife - Library")
            .with_app_id("alquife-gui")
            .with_decorations(false)
            .with_min_inner_size(points((PANEL_WIDTH, PANEL_HEIGHT)))
            .with_inner_size(points(self.initial_size));
        ctx.show_viewport_immediate(egui::ViewportId::from_hash_of("library"), builder, |ui, _| {
            if ui.input(|i| i.viewport().close_requested()) { self.open = false; }
            self.window(ui, state, actions, look);
        });
        // Open it the next time as it was left
        if !self.open { self.initial_size = self.size; }
    }

    fn window(&mut self, ui: &mut Ui, state: &SharedState, actions: &UnboundedSender<UserAction>, look: Look) {
        let area = ui.max_rect();
        let canvas = Canvas { origin: area.min, unit: look.unit };
        let pixels = |points: f32| (points / look.unit + 0.01).floor() as u32;
        self.size = (pixels(area.width()).max(PANEL_WIDTH), pixels(area.height()).max(PANEL_HEIGHT));
        let (width, height) = self.size;
        let colors = &look.skin.window;
        let focused = ui.input(|i| i.viewport().focused.unwrap_or(true));

        ui.painter().rect_filled(area, 0.0, color(colors.window_bg));
        look.sprites.paint(ui, canvas, layout::window_frame(focused, self.size, TITLE, &look.skin.letters));
        if look.skin.letters.is_empty() {
            let center = canvas.rect(0, 0, width, 14).center();
            ui.painter().text(center, Align2::CENTER_CENTER, TITLE, font(canvas), color(colors.window_text));
        }
        let title = ui.interact(canvas.rect(0, 0, width, 14), Id::unique("library title"), Sense::drag());
        if title.drag_started() { ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag); }
        let close = ui.interact(canvas.rect(width - 11, 3, 9, 9), Id::unique("library close"), Sense::click());
        if close.is_pointer_button_down_on() {
            look.sprites.paint(ui, canvas, [Blit { sheet: Sheet::Gen, src: (148, 42), size: (9, 9), dst: (width - 11, 3) }]);
        }
        if close.clicked() { self.open = false; }
        let grip = ui.interact(canvas.rect(width - 20, height - 14, 20, 14), Id::unique("library resize"), Sense::drag())
            .on_hover_cursor(egui::CursorIcon::ResizeNwSe);
        if grip.drag_started() { ui.ctx().send_viewport_cmd(ViewportCommand::BeginResize(egui::ResizeDirection::SouthEast)); }

        let pane = Pane { canvas, look, colors };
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
        pane.label(ui, (x, 23, 34, 14), "Search:");
        let before = self.filter.clone();
        pane.field(ui, "library search", (x + 36, 23, right - x - 36, 14), &mut self.filter, false);
        if self.filter != before { self.first_row = 0; }

        let rows = self.rows(state);
        let (list_top, list_bottom) = (52, bottom - 19);
        let list_width = right - x - SCROLL_WIDTH;
        pane.header(ui, (x, 40, right - x, 12), match self.tab {
            Tab::Artists => "Artist / album",
            Tab::Playlists => "Playlist",
            Tab::Radio => "Station",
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
        if rows.is_empty() || !state.connected && self.tab != Tab::Output {
            let message = if !state.connected { "The server is not connected" } else { "Nothing found" };
            if rows.is_empty() {
                let center = pane.canvas.rect(x, list_top, list_width, list_bottom - list_top).center();
                ui.painter().text(center, Align2::CENTER_CENTER, message, font(pane.canvas), color(pane.colors.item_text));
            }
        }
        self.scroll_bar(ui, pane, (right - SCROLL_WIDTH, list_top, list_bottom - list_top), last_first);

        let target = rows.iter().find(|row| Some(&row.id) == self.selected.as_ref()).map(|row| row.target.clone());
        let mut at = x;
        let mut button = |ui: &mut Ui, name: &str, enabled: bool| {
            let clicked = pane.button(ui, (at, bottom - 15), 47, name, enabled);
            at += 50;
            clicked
        };
        if self.tab == Tab::Output {
            if button(ui, "Use", target.is_some()) { chosen = target; }
            if button(ui, "Refresh", true) { self.outputs = crate::audio::list_sinks(); }
        } else {
            let playable = target.clone().filter(|target| !matches!(target, Target::Nothing));
            if button(ui, "Play", playable.is_some()) { chosen = playable.clone(); }
            if self.tab != Tab::Radio && button(ui, "Add", playable.is_some()) {
                if let Some(Target::Collection(collection)) = playable { open(&rows, &self.selected, collection, false, send); }
            }
            if button(ui, "Refresh", true) { send(UserAction::RefreshLibrary); }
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

    fn scroll_bar(&mut self, ui: &mut Ui, pane: Pane, (x, y, height): (u32, u32, u32), last_first: usize) {
        let Pane { canvas, look, colors } = pane;
        ui.painter().rect_filled(canvas.rect(x, y, SCROLL_WIDTH, height), 0.0, color(colors.scroll_bg));
        for (name, src, top) in [("library up", 0, y), ("library down", 14, y + height - 14)] {
            let response = ui.interact(canvas.rect(x, top, SCROLL_WIDTH, 14), Id::unique(name), Sense::click());
            let pressed = if response.is_pointer_button_down_on() { 28 } else { 0 };
            look.sprites.paint(ui, canvas, [Blit { sheet: Sheet::GenEx, src: (src + pressed, 31), size: (14, 14), dst: (x, top) }]);
            if response.clicked() {
                self.first_row = if src == 0 { self.first_row.saturating_sub(1) } else { (self.first_row + 1).min(last_first) };
            }
        }
        let Some(travel) = (height - 28).checked_sub(HANDLE_HEIGHT).filter(|_| last_first > 0) else { return };
        let bar = ui.interact(canvas.rect(x, y + 14, SCROLL_WIDTH, height - 28), Id::unique("library scroll"), Sense::click_and_drag());
        if let Some(pointer) = bar.interact_pointer_pos() {
            let position = ((pointer.y - canvas.point(0, y + 14).y) / canvas.unit - HANDLE_HEIGHT as f32 / 2.0) / travel.max(1) as f32;
            self.first_row = (position.clamp(0.0, 1.0) * last_first as f32).round() as usize;
        }
        let at = (self.first_row as f32 / last_first as f32 * travel as f32).round() as u32;
        let column = if bar.is_pointer_button_down_on() { 70 } else { 56 };
        look.sprites.paint(ui, canvas, [Blit { sheet: Sheet::GenEx, src: (column, 31), size: (SCROLL_WIDTH, HANDLE_HEIGHT), dst: (x, y + 14 + at) }]);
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

fn font(canvas: Canvas) -> FontId {
    FontId::proportional(FONT_SIZE * canvas.unit)
}

/// Controls of the window, drawn with the skin
#[derive(Clone, Copy)]
struct Pane<'a> {
    canvas: Canvas,
    look: Look<'a>,
    colors: &'a WindowStyle,
}

type Area = (u32, u32, u32, u32);

impl Pane<'_> {
    fn sunken(&self, ui: &Ui, (x, y, width, height): Area) {
        ui.painter().rect_filled(self.canvas.rect(x, y, width, height), 0.0, color(self.colors.divider));
        ui.painter().rect_filled(self.canvas.rect(x + 1, y + 1, width - 2, height - 2), 0.0, color(self.colors.item_bg));
    }

    fn label(&self, ui: &Ui, (x, y, width, height): Area, text: &str) {
        let area = self.canvas.rect(x, y, width, height);
        ui.painter().with_clip_rect(area).text(area.left_center(), Align2::LEFT_CENTER, text, font(self.canvas), color(self.colors.window_text));
    }

    fn header(&self, ui: &Ui, (x, y, width, height): Area, text: &str, detail: &str) {
        let area = self.canvas.rect(x, y, width, height);
        ui.painter().rect_filled(area, 0.0, color(self.colors.header_bg));
        let text_color = color(self.colors.header_text);
        let gap = vec2(4.0 * self.canvas.unit, 0.0);
        ui.painter().text(area.left_center() + gap, Align2::LEFT_CENTER, text, font(self.canvas), text_color);
        let end = area.right_center() - gap - vec2(SCROLL_WIDTH as f32 * self.canvas.unit, 0.0);
        ui.painter().text(end, Align2::RIGHT_CENTER, detail, font(self.canvas), text_color);
    }

    #[allow(clippy::too_many_arguments)]
    fn row_text(&self, ui: &Ui, area: Rect, name: &str, detail: &str, indent: u32, selected: bool, current: bool) {
        let unit = self.canvas.unit;
        if selected { ui.painter().rect_filled(area, 0.0, color(self.colors.selected_bg)); }
        let text = color(match (current, selected) {
            (true, _) => self.look.skin.playlist.current,
            (_, true) => self.colors.selected_text,
            _ => self.colors.item_text,
        });
        let detail = ui.painter().text(area.right_center() - vec2(3.0 * unit, 0.0), Align2::RIGHT_CENTER, detail, font(self.canvas), text);
        let name_area = Rect::from_min_max(area.min + vec2((3 + indent) as f32 * unit, 0.0), pos2(detail.left() - 3.0 * unit, area.bottom()));
        ui.painter().with_clip_rect(name_area).text(name_area.left_center(), Align2::LEFT_CENTER, name, font(self.canvas), text);
    }

    /// Triangle made of skin pixels
    fn arrow(&self, ui: &Ui, area: Rect, open: bool, selected: bool) {
        let fill = color(if selected { self.colors.selected_text } else { self.colors.item_text });
        let canvas = Canvas { origin: area.min, unit: self.canvas.unit };
        for i in 0..3 {
            let piece = if open { canvas.rect(3 + i, 5 + i, 5 - 2 * i, 1) } else { canvas.rect(4 + i, 4 + i, 1, 5 - 2 * i) };
            ui.painter().rect_filled(piece, 0.0, fill);
        }
    }

    fn button(&self, ui: &mut Ui, (x, y): (u32, u32), width: u32, name: &str, enabled: bool) -> bool {
        let area = self.canvas.rect(x, y, width, 15);
        let sense = if enabled { Sense::click() } else { Sense::hover() };
        let response = ui.interact(area, Id::unique(("library button", name)), sense);
        let pressed = enabled && response.is_pointer_button_down_on();
        ui.painter().rect_filled(area, 0.0, color(self.colors.header_bg));
        self.look.sprites.paint(ui, self.canvas, layout::window_button(pressed, (x, y), width));
        let text = color(self.colors.button_text).gamma_multiply(if enabled { 1.0 } else { 0.45 });
        let center = area.center() + if pressed { vec2(1.0, 1.0) * self.canvas.unit } else { vec2(0.0, 0.0) };
        ui.painter().with_clip_rect(area).text(center, Align2::CENTER_CENTER, name, font(self.canvas), text);
        response.clicked()
    }

    fn field(&self, ui: &mut Ui, name: &str, area: Area, value: &mut String, hidden: bool) {
        self.sunken(ui, area);
        let (x, y, width, height) = area;
        let edit = egui::TextEdit::singleline(value)
            .id(Id::unique(("library field", name)))
            .password(hidden)
            .font(font(self.canvas))
            .text_color(color(self.colors.item_text))
            .frame(egui::Frame::NONE)
            .margin(egui::Margin::ZERO)
            .align(egui::Align2::LEFT_CENTER);
        ui.put(self.canvas.rect(x + 3, y + 1, width - 6, height - 2), edit);
    }
}
