//! The main window: player, equalizer and playlist, drawn with the skin. This file has the
//! classic panels and what is common to both looks; `modern` has the look of the library.

mod modern;

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::Receiver;
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::{self, pos2, vec2, Color32, Id, Key, Rect, Sense, Ui, ViewportCommand};
use tokio::sync::mpsc::UnboundedSender;
use tracing::warn;

use super::layout::{self, Blit, EqualizerPanel, MainPanel, Playing, EQ_SLIDER_X, PANEL_HEIGHT, PANEL_WIDTH};
use super::controls::{self, Look, ROW_HEIGHT};
use super::library::{self, Library};
use super::tray::{Request, Requests, Tray};
use super::skin::{Sheet, Skin};
use super::spectrum::{Spectrum, LEVELS};
use super::sprites::{Canvas, Sprites};
use super::own_skin;
use super::store::{self, Store, BASE_SKIN};
use super::window::{valid_playlist_height, Panels, WindowSize};
use crate::app::{format_duration, AppState, ConfigChange, PlaybackState, SharedState, UserAction};
use crate::audio::tap::SampleTap;
use crate::config::equalizer::EQ_BANDS_HZ;

/// Range of the equalizer sliders, in dB
const EQ_RANGE: f32 = 20.0;
/// Characters of the title that fit in the marquee
const TITLE_COLUMNS: usize = 31;

/// What the window needs from the player, copied so that drawing never waits for it
#[derive(Default)]
struct View {
    playback: PlaybackState,
    title: String,
    seconds: f64,
    duration: f64,
    kbps: Option<u32>,
    khz: Option<u32>,
    channels: u16,
    volume: i32,
    repeat: bool,
    non_stop: bool,
    notifications: bool,
    queue_len: usize,
    queue_position: Option<usize>,
    /// Songs on screen: position, text and duration
    rows: Vec<(usize, String, String)>,
    /// Duration of the whole queue and of the selected songs
    total_seconds: i64,
    selected_seconds: i64,
    equalizer_on: bool,
    bands: [f32; 10],
    preamp: f32,
    presets: Vec<String>,
    preset: usize,
}

impl View {
    fn read(state: &AppState, first_row: usize, rows: usize, selection: &BTreeSet<usize>) -> Self {
        let playing = &state.now_playing;
        let title = match (&state.notification, &playing.song) {
            (Some(notification), _) => notification.message.clone(),
            (None, Some(song)) => {
                let number = state.queue_position.filter(|_| !state.playing_radio).map(|p| format!("{}. ", p + 1)).unwrap_or_default();
                let length = if playing.duration > 0.0 { format!(" ({})", format_duration(playing.duration)) } else { String::new() };
                format!("{number}{}{length}", song_name(song))
            }
            (None, None) => format!("Alquife {}", env!("CARGO_PKG_VERSION")),
        };
        let seconds = |song: &crate::subsonic::models::Child| i64::from(song.duration.unwrap_or(0));
        Self {
            playback: playing.state,
            title,
            seconds: playing.position,
            duration: if state.playing_radio { 0.0 } else { playing.duration },
            kbps: playing.song.as_ref().and_then(|s| s.bit_rate).and_then(|rate| u32::try_from(rate).ok()),
            khz: playing.sample_rate.map(|rate| rate / 1000),
            channels: match playing.channels.as_deref() { None => 0, Some("Mono") => 1, Some(_) => 2 },
            volume: state.volume,
            repeat: state.config.repeat_queue,
            non_stop: state.config.non_stop_mode,
            notifications: state.config.notifications_enabled,
            queue_len: state.queue.len(),
            queue_position: state.queue_position,
            rows: state.queue.iter().enumerate().skip(first_row).take(rows)
                .map(|(i, song)| (i, format!("{}. {}", i + 1, song_name(song)), short_duration(seconds(song)))).collect(),
            total_seconds: state.queue.iter().map(seconds).sum(),
            selected_seconds: selection.iter().filter_map(|i| state.queue.get(*i)).map(seconds).sum(),
            equalizer_on: state.settings_state.equalizer_enabled,
            bands: state.settings_state.current_equalizer_preset().bands,
            preamp: state.config.equalizer_preamp,
            presets: state.settings_state.equalizer_presets.iter().map(|p| p.name.clone()).collect(),
            preset: state.settings_state.equalizer_preset_index,
        }
    }
}

fn song_name(song: &crate::subsonic::models::Child) -> String {
    match song.artist.as_deref().filter(|artist| !artist.is_empty()) {
        Some(artist) => format!("{artist} - {}", song.title),
        None => song.title.clone(),
    }
}

/// Duration as Winamp shows it, without a leading zero
fn short_duration(seconds: i64) -> String {
    if seconds >= 3600 {
        format!("{}:{:02}:{:02}", seconds / 3600, seconds / 60 % 60, seconds % 60)
    } else {
        format!("{}:{:02}", seconds / 60, seconds % 60)
    }
}

/// Part of a long title visible after `steps` movements
fn marquee(title: &str, steps: usize) -> String {
    if title.chars().count() <= TITLE_COLUMNS {
        return title.to_string();
    }
    let looped: Vec<char> = title.chars().chain("  ***  ".chars()).collect();
    looped.iter().cycle().skip(steps % looped.len()).take(TITLE_COLUMNS).collect()
}

fn visible_rows(height: u32) -> usize {
    ((height - 58) / ROW_HEIGHT) as usize
}

/// Slider position (0 to 1) to dB, with a stop at zero
fn slider_to_db(value: f32) -> f32 {
    let db = (value.clamp(0.0, 1.0) * 2.0 - 1.0) * EQ_RANGE;
    if db.abs() < 0.8 { 0.0 } else { (db * 2.0).round() / 2.0 }
}

fn db_to_slider(db: f32) -> f32 {
    (db / EQ_RANGE + 1.0) / 2.0
}

pub struct Player {
    state: SharedState,
    actions: UnboundedSender<UserAction>,
    tap: Arc<SampleTap>,
    view: View,

    store: Option<Store>,
    /// Lends the pieces that other skins lack
    base: Skin,
    skin: Rc<Skin>,
    /// File name, empty for the skin of Alquife
    skin_name: String,
    sprites: Rc<Sprites>,
    problem: Option<String>,

    /// Size of a skin pixel, 0 to choose it from the screen
    scale: u8,
    show_equalizer: bool,
    show_playlist: bool,
    playlist_height: u32,
    /// Winamp panels instead of the look of the library
    classic: bool,
    /// Size of the window with the look of the library, in skin pixels
    size: (u32, u32),
    /// Rows of the playlist that fit in the window
    visible_rows: usize,
    /// When it changed, until it is saved
    height_changed: Option<Instant>,
    window: WindowSize,
    saved_unit: f32,

    selection: BTreeSet<usize>,
    /// Where a selection with Shift starts
    anchor: usize,
    first_row: usize,
    /// Part of a row left over from the mouse wheel
    wheel_rest: f32,
    followed_position: Option<usize>,
    balance: f32,
    /// Position being dragged, sent when released
    seeking: Option<f32>,
    dragged_band: Option<(usize, f32)>,
    spectrum: Spectrum,
    started: Instant,
    last_frame: Instant,
    library: Library,
    /// The window has the size for the library
    library_shown: bool,

    runtime: tokio::runtime::Handle,
    requests: Requests,
    requested: Receiver<Request>,
    tray: Option<Tray>,
    /// The window is in the system tray
    hidden: bool,
    /// Where the window was, to open it again there. Wayland does not tell.
    pub position: Option<egui::Pos2>,
}

impl Player {
    pub fn new(
        state: SharedState,
        actions: UnboundedSender<UserAction>,
        tap: Arc<SampleTap>,
        skin_file: Option<PathBuf>,
        runtime: tokio::runtime::Handle,
    ) -> Self {
        let (sender, requested) = std::sync::mpsc::channel();
        let config = state.blocking_read().config.clone();
        let store = crate::config::paths::skins_dir().map(Store::new);
        let unit = if (0.25..=16.0).contains(&config.gui_unit) { config.gui_unit } else { config.gui_scale.clamp(2, 4) as f32 };
        let mut player = Self {
            view: View::default(),
            store,
            base: own_skin::skin(),
            skin: Rc::new(own_skin::skin()),
            skin_name: String::new(),
            sprites: Rc::default(),
            problem: None,
            scale: config.gui_scale.min(4),
            show_equalizer: config.gui_show_equalizer,
            show_playlist: config.gui_show_playlist,
            playlist_height: valid_playlist_height(config.gui_playlist_height),
            classic: config.gui_classic,
            size: modern::valid_size(config.gui_width, config.gui_height),
            visible_rows: 8,
            height_changed: None,
            window: WindowSize::new(unit),
            saved_unit: config.gui_unit,
            selection: BTreeSet::new(),
            anchor: 0,
            first_row: 0,
            wheel_rest: 0.0,
            followed_position: None,
            balance: 0.0,
            seeking: None,
            dragged_band: None,
            spectrum: Spectrum::default(),
            started: Instant::now(),
            last_frame: Instant::now(),
            library: Library::new(&config),
            library_shown: false,
            runtime,
            requests: Requests { sender, context: Arc::default() },
            requested,
            tray: None,
            hidden: false,
            position: None,
            state,
            actions,
            tap,
        };
        player.load_base();
        match skin_file {
            Some(path) => match store::read(&path, Some(&player.base)) {
                Ok(skin) => player.show_skin(skin),
                Err(e) => player.fail(e),
            },
            None => player.load_skin(&config.gui_skin),
        }
        player
    }

    /// Size to open the window with
    pub fn initial_size(&self) -> egui::Vec2 {
        if !self.shows_classic() {
            let [whole, smallest] = self.whole_size();
            let (width, height) = self.window.fitting(whole, smallest);
            return vec2(width as f32, height as f32) * self.window.unit;
        }
        self.panels().size(self.window.unit)
    }

    fn panels(&self) -> Panels {
        Panels {
            equalizer: self.show_equalizer,
            playlist: self.show_playlist.then_some(self.playlist_height),
            library: if self.library.open { self.library.width } else { 0 },
        }
    }

    /// A window has just been opened to draw the player
    pub fn attach(&mut self, ctx: &egui::Context) {
        self.window.opened();
        self.library_shown = self.library.open;
        self.load_textures(ctx);
        if let Ok(mut context) = self.requests.context.lock() { *context = Some(ctx.clone()); }
        // Not before: on Windows it would decide the scale of the whole program
        if self.tray.is_none() {
            self.tray = Some(Tray::new(self.requests.clone(), self.actions.downgrade(), &self.runtime));
        }
    }

    /// To talk to the window from other threads
    pub fn requests(&self) -> Requests {
        self.requests.clone()
    }

    /// Whether the window has been closed only to open it again: with another size, or when the
    /// user asks for it if it is in the tray
    pub fn wants_new_window(&mut self) -> bool {
        if self.window.reopen { return true; }
        // Windows hides the window without closing it
        if !self.hidden || cfg!(windows) { return false; }
        self.hidden = false;
        !matches!(self.requested.recv(), Ok(Request::Quit) | Err(_))
    }

    /// Send the window to the system tray, or minimize it if there is none
    fn minimize(&mut self, ctx: &egui::Context) {
        if !self.tray.as_ref().is_some_and(Tray::is_available) {
            ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
            return;
        }
        self.hidden = true;
        // Wayland cannot hide a window
        ctx.send_viewport_cmd(if cfg!(windows) { ViewportCommand::Visible(false) } else { ViewportCommand::Close });
    }

    fn attend(&mut self, ctx: &egui::Context, request: Request) {
        match request {
            Request::Quit => ctx.send_viewport_cmd(ViewportCommand::Close),
            Request::TrayLost if !self.hidden => {}
            // Minimized from the taskbar, it is not in sight either
            Request::Toggle if !self.hidden && !ctx.input(|i| i.viewport().minimized.unwrap_or(false)) => self.minimize(ctx),
            Request::Show | Request::Toggle | Request::TrayLost if cfg!(windows) => {
                self.hidden = false;
                for command in [ViewportCommand::Visible(true), ViewportCommand::Minimized(false), ViewportCommand::Focus] {
                    ctx.send_viewport_cmd(command);
                }
            }
            Request::Show | Request::Toggle | Request::TrayLost => {
                // On Wayland only a new window can come to the front
                let focused = ctx.input(|i| i.viewport().focused == Some(true));
                if self.hidden || !focused {
                    self.hidden = false;
                    self.window.reopen_now(ctx);
                }
            }
        }
    }

    fn send(&self, action: UserAction) {
        // The engine only ends when the program does
        let _ = self.actions.send(action);
    }

    fn change(&self, change: ConfigChange) {
        self.send(UserAction::ChangeConfig(change));
    }

    fn fail(&mut self, message: String) {
        warn!("{}", message);
        self.problem = Some(message);
    }

    fn load_base(&mut self) {
        let Some(store) = &self.store else { return };
        if !store.list().iter().any(|name| name == BASE_SKIN) { return; }
        match store.load(BASE_SKIN, Some(&self.base)) {
            Ok(skin) => self.base = skin,
            Err(e) => self.fail(e),
        }
    }

    /// Whether the classic panels are on screen: not all the skins have them
    fn shows_classic(&self) -> bool {
        self.classic && self.skin.classic
    }

    /// If it cannot be read, the current skin stays
    fn load_skin(&mut self, name: &str) {
        let skin = match &self.store {
            Some(store) if !name.is_empty() => store.load(name, Some(&self.base)),
            _ => Ok(own_skin::skin()),
        };
        match skin {
            Ok(skin) => {
                self.skin_name = name.to_string();
                self.show_skin(skin);
            }
            Err(e) => self.fail(e),
        }
    }

    fn show_skin(&mut self, skin: Skin) {
        self.problem = (!skin.damaged.is_empty())
            .then(|| format!("This skin has damaged files: {}", skin.damaged.join(", ")));
        self.skin = Rc::new(skin);
        self.sprites = Rc::default();
    }

    fn load_textures(&mut self, ctx: &egui::Context) {
        self.sprites = Rc::new(Sprites::load(ctx, &self.skin));
        ctx.set_global_style(controls::style(&self.skin.window));
    }

    /// Skins dropped on the window. Wayland does not support it yet (winit 0.30).
    fn install_dropped(&mut self, ctx: &egui::Context) {
        let dropped = ctx.input(|input| input.raw.dropped_files.iter().map(|file| file.path().to_path_buf()).next());
        let (Some(path), Some(store)) = (dropped, &self.store) else { return };
        match store.install(&path, Some(&self.base)) {
            Ok(name) => self.choose_skin(ctx, &name),
            Err(e) => self.fail(e),
        }
    }

    fn open_skins_folder(&mut self) {
        let Some(store) = &self.store else { return };
        if let Err(e) = store.open_folder() { self.fail(e); }
    }

    fn choose_skin(&mut self, ctx: &egui::Context, name: &str) {
        let classic = self.shows_classic();
        self.load_skin(name);
        // The size of the window is different with the other look
        if self.shows_classic() != classic { self.window.reopen_now(ctx); }
        if self.skin_name == name { self.change(ConfigChange::Skin(name.to_string())); }
    }

    // ── Drawing ─────────────────────────────────────────────────────────────

    fn paint(&self, ui: &Ui, canvas: Canvas, blits: impl IntoIterator<Item = Blit>) {
        self.sprites.paint(ui, canvas, blits);
    }

    /// Area that reacts to clicks. While pressed, it shows `pressed` at its place.
    fn button(&self, ui: &Ui, canvas: Canvas, name: &str, area: (u32, u32, u32, u32), pressed: Option<(Sheet, u32, u32)>) -> egui::Response {
        let (x, y, width, height) = area;
        let response = ui.interact(canvas.rect(x, y, width, height), Id::unique(name), Sense::click());
        if let Some((sheet, src_x, src_y)) = pressed {
            if response.is_pointer_button_down_on() {
                self.paint(ui, canvas, [Blit { sheet, src: (src_x, src_y), size: (width, height), dst: (x, y) }]);
            }
        }
        response
    }

    /// Value from 0 to 1 while a horizontal slider is dragged. `thumb` is the width of its handle.
    fn slider(&self, ui: &Ui, canvas: Canvas, name: &str, area: (u32, u32, u32, u32), thumb: u32) -> (egui::Response, Option<f32>) {
        let (x, y, width, height) = area;
        let response = ui.interact(canvas.rect(x, y, width, height), Id::unique(name), Sense::click_and_drag());
        let value = response.interact_pointer_pos().map(|pointer| {
            let position = (pointer.x - canvas.point(x, y).x) / canvas.unit - thumb as f32 / 2.0;
            (position / (width - thumb) as f32).clamp(0.0, 1.0)
        });
        (response, value)
    }

    fn title_bar(&self, ui: &Ui, canvas: Canvas, name: &str) {
        let response = ui.interact(canvas.rect(0, 0, PANEL_WIDTH, 14), Id::unique(name), Sense::drag());
        if response.drag_started() {
            ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
        }
    }

    fn main_window(&mut self, ui: &mut Ui, canvas: Canvas, focused: bool) {
        let playing = match self.view.playback {
            PlaybackState::Stopped => Playing::Stopped,
            PlaybackState::Playing => Playing::Playing,
            PlaybackState::Paused => Playing::Paused,
        };
        let active = playing != Playing::Stopped;
        let (position, seconds) = self.shown_position();
        let title = marquee(&self.view.title, (self.started.elapsed().as_millis() / 220) as usize);
        self.paint(ui, canvas, layout::main_panel(&MainPanel {
            focused,
            playing,
            seconds: seconds as u32,
            title: &title,
            kbps: self.view.kbps.filter(|_| active),
            khz: self.view.khz.filter(|_| active),
            channels: if active { self.view.channels } else { 0 },
            volume: self.view.volume as f32 / 100.0,
            balance: self.balance,
            position,
            shuffle: false,
            repeat: self.view.repeat,
            equalizer_open: self.show_equalizer,
            playlist_open: self.show_playlist,
        }));
        self.analyzer(ui, canvas);

        self.title_bar(ui, canvas, "main title");
        let menu = self.button(ui, canvas, "menu", (6, 3, 9, 9), Some((Sheet::TitleBar, 0, 9)));
        self.main_menu(&menu);
        if self.button(ui, canvas, "minimize", (244, 3, 9, 9), Some((Sheet::TitleBar, 9, 9))).clicked() {
            self.minimize(ui.ctx());
        }
        if self.button(ui, canvas, "scale", (254, 3, 9, 9), Some((Sheet::TitleBar, 9, 18))).on_hover_text("Change size").clicked() {
            self.next_scale();
        }
        if self.button(ui, canvas, "close", (264, 3, 9, 9), Some((Sheet::TitleBar, 18, 9))).clicked() {
            ui.ctx().send_viewport_cmd(ViewportCommand::Close);
        }

        for (i, (name, action)) in [
            ("Previous", UserAction::Previous), ("Play", UserAction::Play), ("Pause", UserAction::TogglePause),
            ("Stop", UserAction::Stop), ("Next", UserAction::Next),
        ].into_iter().enumerate() {
            let x = i as u32 * 23;
            let width = if i == 4 { 22 } else { 23 };
            if self.button(ui, canvas, name, (16 + x, 88, width, 18), Some((Sheet::CButtons, x, 18))).clicked() {
                self.send(action);
            }
        }
        if self.button(ui, canvas, "eject", (136, 89, 22, 16), Some((Sheet::CButtons, 114, 16))).on_hover_text("Library").clicked() {
            self.library.open();
        }
        if self.button(ui, canvas, "shuffle", (164, 89, 46, 15), Some((Sheet::ShufRep, 28, 15))).on_hover_text("Shuffle the queue").clicked() {
            self.selection.clear();
            self.send(UserAction::ShuffleQueue);
        }
        let row = if self.view.repeat { 45 } else { 15 };
        if self.button(ui, canvas, "repeat", (210, 89, 28, 15), Some((Sheet::ShufRep, 0, row))).clicked() {
            self.change(ConfigChange::Repeat(!self.view.repeat));
        }
        let row = |open: bool| if open { 73 } else { 61 };
        if self.button(ui, canvas, "eq", (219, 58, 23, 12), Some((Sheet::ShufRep, 46, row(self.show_equalizer)))).clicked() {
            self.toggle_equalizer();
        }
        if self.button(ui, canvas, "pl", (242, 58, 23, 12), Some((Sheet::ShufRep, 69, row(self.show_playlist)))).clicked() {
            self.toggle_playlist();
        }

        let (_, volume) = self.slider(ui, canvas, "volume", (107, 57, 65, 13), 14);
        self.move_volume(volume);
        let (_, balance) = self.slider(ui, canvas, "balance", (177, 57, 38, 13), 14);
        self.move_balance(balance);
        if position.is_some() {
            let (response, value) = self.slider(ui, canvas, "position", (16, 72, 248, 10), 29);
            self.move_position(&response, value);
        } else {
            self.seeking = None;
        }
    }

    /// Position from 0 to 1, if it can be moved, and seconds to show
    fn shown_position(&self) -> (Option<f32>, f64) {
        let movable = self.view.playback != PlaybackState::Stopped && self.view.duration > 0.0;
        let position = movable.then(|| self.seeking.unwrap_or((self.view.seconds / self.view.duration) as f32));
        (position, self.seeking.map_or(self.view.seconds, |position| position as f64 * self.view.duration))
    }

    fn move_volume(&mut self, volume: Option<f32>) {
        if let Some(volume) = volume {
            let volume = (volume * 100.0).round() as i32;
            if volume != self.view.volume {
                self.view.volume = volume;
                self.send(UserAction::SetVolume(volume));
            }
        }
    }

    fn move_balance(&mut self, balance: Option<f32>) {
        if let Some(balance) = balance {
            let balance = balance * 2.0 - 1.0;
            let balance = if balance.abs() < 0.2 { 0.0 } else { balance };
            if balance != self.balance {
                self.balance = balance;
                self.send(UserAction::SetBalance(balance));
            }
        }
    }

    /// Seeks when the slider is released
    fn move_position(&mut self, response: &egui::Response, value: Option<f32>) {
        if response.clicked() || response.drag_stopped() {
            if let Some(position) = value.or(self.seeking) {
                let seconds = position as f64 * self.view.duration;
                self.view.seconds = seconds;
                self.send(UserAction::Seek(seconds));
            }
            self.seeking = None;
        } else if response.is_pointer_button_down_on() {
            self.seeking = value.or(self.seeking);
        } else {
            self.seeking = None;
        }
    }

    fn analyzer(&self, ui: &Ui, canvas: Canvas) {
        let skin = self.skin.clone();
        let color = |index: usize| { let [r, g, b] = skin.vis_colors[index]; Color32::from_rgb(r, g, b) };
        for (i, (bar, peak)) in self.spectrum.bars.iter().zip(self.spectrum.peaks).enumerate() {
            let x = 24 + i as u32 * 4;
            let height = bar.round() as u32;
            for level in 0..height {
                // Colors go from the top (2) to the bottom (17)
                ui.painter().rect_filled(canvas.rect(x, 58 - level, 3, 1), 0.0, color(17 - level as usize));
            }
            let peak = (peak.round() as u32).min(LEVELS as u32);
            if peak > 0 {
                ui.painter().rect_filled(canvas.rect(x, 59 - peak, 3, 1), 0.0, color(23));
            }
        }
    }

    fn equalizer_window(&mut self, ui: &mut Ui, canvas: Canvas, focused: bool) {
        let (bands, preamp) = self.shown_bands();
        let mut sliders = [db_to_slider(preamp); 11];
        for (slider, db) in sliders[1..].iter_mut().zip(bands) { *slider = db_to_slider(db); }
        self.paint(ui, canvas, layout::equalizer_panel(&EqualizerPanel { focused, enabled: self.view.equalizer_on, auto: false, sliders }));
        self.curve(ui, canvas, &bands, preamp);

        self.title_bar(ui, canvas, "eq title");
        if self.button(ui, canvas, "eq close", (264, 3, 9, 9), Some((Sheet::EqMain, 0, 125))).clicked() {
            self.toggle_equalizer();
        }
        let column = if self.view.equalizer_on { 187 } else { 128 };
        if self.button(ui, canvas, "eq on", (14, 18, 26, 12), Some((Sheet::EqMain, column, 119))).clicked() {
            self.send(UserAction::SetEqualizerEnabled(!self.view.equalizer_on));
        }
        let presets = self.button(ui, canvas, "presets", (217, 18, 44, 12), Some((Sheet::EqMain, 224, 176)));
        self.presets_menu(&presets);

        for (i, x) in EQ_SLIDER_X.into_iter().enumerate() {
            let area = canvas.rect(x, 38, 14, 63);
            let response = ui.interact(area, Id::unique(("eq band", i)), Sense::click_and_drag());
            let from_top = response.interact_pointer_pos().map(|pointer| ((pointer.y - area.top()) / canvas.unit - 5.5) / 51.0);
            let db = if i == 0 { preamp } else { bands[i - 1] };
            self.move_band(response, i, db, from_top);
        }
    }

    fn presets_menu(&self, button: &egui::Response) {
        egui::Popup::menu(button).show(|ui| {
            scroll_menu(ui, |ui| for (i, name) in self.view.presets.iter().enumerate() {
                if ui.selectable_label(i == self.view.preset, name).clicked() {
                    self.send(UserAction::SetEqualizerPreset(i));
                    ui.close();
                }
            });
        });
    }

    /// Slider 0 is the preamp. `from_top` is where the pointer holds it, from 0 to 1.
    fn move_band(&mut self, response: egui::Response, i: usize, db: f32, from_top: Option<f32>) {
        let label = if i == 0 { "Preamp".to_string() } else { format!("{} Hz", EQ_BANDS_HZ[i - 1]) };
        if let Some(from_top) = from_top {
            let new = slider_to_db(1.0 - from_top);
            if new != db {
                self.send(if i == 0 { UserAction::SetPreamp(new) } else { UserAction::SetEqualizerBand { band: i - 1, gain: new } });
            }
            self.dragged_band = Some((i, new));
        }
        if response.clicked() || response.drag_stopped() {
            self.dragged_band = None;
            self.send(UserAction::SaveEqualizer);
        }
        response.on_hover_text(format!("{label}: {db:+.1} dB"));
    }

    /// Bands and preamp to show: the engine takes a moment to confirm the slider that is moving
    fn shown_bands(&self) -> ([f32; 10], f32) {
        let (mut bands, mut preamp) = (self.view.bands, self.view.preamp);
        match self.dragged_band {
            Some((0, db)) => preamp = db,
            Some((band, db)) => bands[band - 1] = db,
            None => {}
        }
        (bands, preamp)
    }

    /// Curve through the ten bands, with the colors of the skin
    fn curve(&self, ui: &Ui, canvas: Canvas, bands: &[f32; 10], preamp: f32) {
        let row = |db: f32| ((1.0 - db_to_slider(db)).clamp(0.0, 1.0) * 18.0).round() as u32;
        self.paint(ui, canvas, [Blit { sheet: Sheet::EqMain, src: (0, 314), size: (113, 1), dst: (86, 17 + row(preamp)) }]);
        let mut previous = None;
        for x in 0..109u32 {
            let at = x as f32 / 108.0 * 9.0;
            let i = (at as usize).min(8);
            let point = |i: isize| bands[i.clamp(0, 9) as usize];
            let y = row(spline(point(i as isize - 1), bands[i], bands[i + 1], point(i as isize + 2), at - i as f32));
            let from = previous.map_or(y, |p: u32| if p < y { p + 1 } else if p > y { p - 1 } else { y });
            let (top, bottom) = (from.min(y), from.max(y));
            self.paint(ui, canvas, (top..=bottom).map(|y| Blit { sheet: Sheet::EqMain, src: (115, 294 + y), size: (1, 1), dst: (88 + x, 17 + y) }));
            previous = Some(y);
        }
    }

    fn playlist_window(&mut self, ui: &mut Ui, canvas: Canvas, focused: bool) {
        let style = self.skin.playlist.clone();
        let height = self.playlist_height;
        let rows = visible_rows(height);
        self.visible_rows = rows;
        let last_first = self.view.queue_len.saturating_sub(rows);
        let bottom = height - 38;
        let color = |[r, g, b]: [u8; 3]| Color32::from_rgb(r, g, b);
        self.paint(ui, canvas, layout::playlist_frame(focused, height));

        let list = canvas.rect(12, 20, 243, height - 58);
        ui.painter().rect_filled(list, 0.0, color(style.normal_bg));
        let font = egui::FontId::proportional(9.5 * canvas.unit);
        let (mut play, mut clicked) = (None, None);
        for (line, (index, name, duration)) in self.view.rows.iter().take(rows).enumerate() {
            let y = 23 + line as u32 * ROW_HEIGHT;
            let area = canvas.rect(12, y, 243, ROW_HEIGHT);
            let response = ui.interact(area, Id::unique(("song", line)), Sense::click());
            if self.selection.contains(index) {
                ui.painter().rect_filled(area, 0.0, color(style.selected_bg));
            }
            let text_color = color(if self.view.queue_position == Some(*index) { style.current } else { style.normal });
            let time = ui.painter().text(area.right_center() - vec2(3.0 * canvas.unit, 0.0), egui::Align2::RIGHT_CENTER, duration, font.clone(), text_color);
            let name_area = Rect::from_min_max(area.min + vec2(2.0 * canvas.unit, 0.0), pos2(time.left() - 4.0 * canvas.unit, area.bottom()));
            ui.painter().with_clip_rect(name_area).text(name_area.left_center(), egui::Align2::LEFT_CENTER, name, font.clone(), text_color);

            if response.double_clicked() {
                play = Some(*index);
            } else if response.clicked() {
                clicked = Some(*index);
            }
        }
        if let Some(index) = clicked { self.select(ui, index); }
        if let Some(index) = play { self.send(UserAction::PlayPosition(index)); }

        // Scroll with the wheel and the bar
        if ui.rect_contains_pointer(canvas.rect(0, 20, PANEL_WIDTH, height - 58)) {
            let wheel = ui.input(|i| i.smooth_scroll_delta.y);
            self.wheel(wheel / (ROW_HEIGHT as f32 * canvas.unit), last_first);
        }
        let travel = height - 58 - 18;
        let bar = ui.interact(canvas.rect(260, 20, 8, height - 58), Id::unique("scroll"), Sense::click_and_drag());
        if let Some(pointer) = bar.interact_pointer_pos() {
            let position = ((pointer.y - canvas.point(0, 20).y) / canvas.unit - 9.0) / travel as f32;
            self.first_row = (position.clamp(0.0, 1.0) * last_first as f32).round() as usize;
        }
        self.first_row = self.first_row.min(last_first);
        let thumb = if last_first == 0 { 0 } else { (self.first_row as f32 / last_first as f32 * travel as f32).round() as u32 };
        let column = if bar.is_pointer_button_down_on() { 61 } else { 52 };
        self.paint(ui, canvas, [Blit { sheet: Sheet::PlEdit, src: (column, 53), size: (8, 18), dst: (260, 20 + thumb) }]);

        // Times and small transport buttons
        let times = format!("{}/{}", short_duration(self.view.selected_seconds), short_duration(self.view.total_seconds));
        self.paint(ui, canvas, layout::text(&times, (132, bottom + 10), 90));
        if self.view.playback != PlaybackState::Stopped {
            let seconds = self.view.seconds as u64;
            self.paint(ui, canvas, layout::text(&format!("{:02}", seconds / 60 % 100), (191, bottom + 23), 10));
            self.paint(ui, canvas, layout::text(&format!("{:02}", seconds % 60), (206, bottom + 23), 10));
        }
        for (i, action) in [UserAction::Previous, UserAction::Play, UserAction::TogglePause, UserAction::Stop, UserAction::Next].into_iter().enumerate() {
            if self.button(ui, canvas, &format!("pl button {i}"), (128 + i as u32 * 10, bottom + 22, 10, 10), None).clicked() {
                self.send(action);
            }
        }
        if self.button(ui, canvas, "pl eject", (178, bottom + 22, 10, 10), None).clicked() { self.library.open(); }

        self.title_bar(ui, canvas, "pl title");
        if self.button(ui, canvas, "pl close", (264, 3, 9, 9), Some((Sheet::PlEdit, 52, 42))).clicked() { self.toggle_playlist(); }
        self.playlist_menus(ui, canvas, bottom + 8);

        let grip = ui.interact(canvas.rect(255, height - 20, 20, 20), Id::unique("resize"), Sense::drag())
            .on_hover_cursor(egui::CursorIcon::ResizeVertical);
        // The system resizes the window and the playlist follows it
        if grip.drag_started() { ui.ctx().send_viewport_cmd(ViewportCommand::BeginResize(egui::ResizeDirection::South)); }
    }

    /// Click on a song
    fn select(&mut self, ui: &Ui, index: usize) {
        let modifiers = ui.input(|i| i.modifiers);
        if modifiers.shift {
            self.selection = (self.anchor.min(index)..=self.anchor.max(index)).collect();
            return;
        }
        if modifiers.command {
            if !self.selection.remove(&index) { self.selection.insert(index); }
        } else {
            self.selection = BTreeSet::from([index]);
        }
        self.anchor = index;
    }

    fn wheel(&mut self, rows: f32, last_first: usize) {
        // Small movements of a touchpad add up until they make a whole row
        self.wheel_rest += rows;
        let whole = self.wheel_rest.trunc();
        self.wheel_rest -= whole;
        self.first_row = (self.first_row as f32 - whole).clamp(0.0, last_first as f32) as usize;
    }

    fn playlist_menus(&mut self, ui: &Ui, canvas: Canvas, y: u32) {
        let menu = |x: u32, name: &str| self.button(ui, canvas, name, (x, y, 22, 18), None);
        let add = menu(14, "add").on_hover_text("Add from the library");
        let (remove, select, misc, list) = (menu(43, "rem"), menu(72, "sel"), menu(101, "misc"), menu(231, "list"));
        if add.clicked() { self.library.open(); }
        self.song_menus(&remove, &select, &misc);
        egui::Popup::menu(&list).show(|ui| {
            if ui.button("Open library").clicked() { self.library.open(); }
        });
    }

    fn song_menus(&mut self, remove: &egui::Response, select: &egui::Response, misc: &egui::Response) {
        let all = 0..self.view.queue_len;
        egui::Popup::menu(remove).show(|ui| {
            if ui.button("Remove selected").clicked() { self.remove_selected(); }
            if ui.button("Keep only selected").clicked() {
                self.send(UserAction::RemoveFromQueue(all.clone().filter(|i| !self.selection.contains(i)).collect()));
                self.selection.clear();
            }
            if ui.button("Remove all").clicked() {
                self.send(UserAction::RemoveFromQueue(all.clone().collect()));
                self.selection.clear();
            }
        });
        egui::Popup::menu(select).show(|ui| {
            if ui.button("Select all").clicked() { self.selection = all.clone().collect(); }
            if ui.button("Select none").clicked() { self.selection.clear(); }
            if ui.button("Invert selection").clicked() {
                self.selection = all.clone().filter(|i| !self.selection.contains(i)).collect();
            }
        });
        egui::Popup::menu(misc).show(|ui| {
            if ui.button("Shuffle").clicked() { self.selection.clear(); self.send(UserAction::ShuffleQueue); }
            if ui.button("Go to current song").clicked() { self.followed_position = None; }
        });
    }

    fn remove_selected(&mut self) {
        self.send(UserAction::RemoveFromQueue(self.selection.iter().copied().collect()));
        self.selection.clear();
    }

    fn main_menu(&mut self, button: &egui::Response) {
        let ctx = button.ctx.clone();
        egui::Popup::menu(button).show(|ui| scroll_menu(ui, |ui| {
            if ui.button("Library and server…").clicked() { self.library.open(); }
            ui.separator();
            ui.label("Skin");
            let skins = self.store.as_ref().map(Store::list).unwrap_or_default();
            if ui.selectable_label(self.skin_name.is_empty(), "Alquife").clicked() { self.choose_skin(&ctx, ""); }
            for name in skins {
                if ui.selectable_label(name == self.skin_name, name.trim_end_matches(".wsz")).clicked() {
                    self.choose_skin(&ctx, &name);
                }
            }
            if ui.button("Add skins (.wsz)…").on_hover_text("Opens the folder where they are kept").clicked() {
                self.open_skins_folder();
            }
            ui.separator();
            ui.horizontal(|ui| {
                ui.label("Size");
                for (scale, name) in [(0, "Auto"), (1, "1x"), (2, "2x"), (3, "3x"), (4, "4x")] {
                    if ui.selectable_label(self.scale == scale, name).clicked() {
                        self.set_scale(scale);
                        if !self.shows_classic() { self.rescale(&ctx); }
                    }
                }
            });
            let classic = egui::Button::selectable(self.shows_classic(), "Classic Winamp panels");
            if ui.add_enabled(self.skin.classic, classic).on_disabled_hover_text("Choose a skin that has them").clicked() {
                self.classic = !self.classic;
                self.change(ConfigChange::Classic(self.classic));
                self.window.reopen_now(&ctx);
            }
            ui.separator();
            if ui.selectable_label(self.view.non_stop, "Continue with similar songs").clicked() {
                self.change(ConfigChange::NonStop(!self.view.non_stop));
            }
            if ui.selectable_label(self.view.notifications, "Desktop notifications").clicked() {
                self.change(ConfigChange::Notifications(!self.view.notifications));
            }
            ui.separator();
            if ui.button("Minimize").clicked() { self.minimize(&ctx); }
            if ui.button("Quit").clicked() { ctx.send_viewport_cmd(ViewportCommand::Close); }
        }));
    }

    // ── Window ──────────────────────────────────────────────────────────────

    fn toggle_equalizer(&mut self) {
        self.show_equalizer = !self.show_equalizer;
        self.window.may_reopen = true;
        self.change(ConfigChange::ShowEqualizer(self.show_equalizer));
    }

    fn toggle_playlist(&mut self) {
        self.show_playlist = !self.show_playlist;
        self.window.may_reopen = true;
        self.change(ConfigChange::ShowPlaylist(self.show_playlist));
    }

    fn set_scale(&mut self, scale: u8) {
        self.scale = scale;
        self.window.may_reopen = true;
        self.change(ConfigChange::Scale(scale));
    }

    fn next_scale(&mut self) {
        let current = if self.scale == 0 { self.window.automatic_scale() } else { self.scale };
        self.set_scale(if current >= 3 { 1 } else { current + 1 });
    }

    fn save_unit(&mut self) {
        if self.window.unit != self.saved_unit {
            self.saved_unit = self.window.unit;
            self.change(ConfigChange::Unit(self.saved_unit));
        }
    }

    fn fit_window(&mut self, ctx: &egui::Context, area: Rect) -> Canvas {
        let height = self.playlist_height;
        let mut panels = self.panels();
        let unit = self.window.update(ctx, self.scale, &mut panels);
        if let Some(height) = panels.playlist { self.playlist_height = height; }
        if self.playlist_height != height { self.height_changed = Some(Instant::now()); }
        if let Some(changed) = self.height_changed {
            if changed.elapsed() > Duration::from_millis(500) {
                self.height_changed = None;
                self.change(ConfigChange::PlaylistHeight(self.playlist_height));
            } else {
                ctx.request_repaint_after(Duration::from_millis(550));
            }
        }
        self.save_unit();
        // In the middle when the system gives more room than needed
        let used = panels.size(unit);
        let screen = ctx.pixels_per_point();
        let margin = ((area.size() - used).max(egui::Vec2::ZERO) / 2.0 * screen).floor() / screen;
        Canvas { origin: area.min + margin, unit }
    }

    fn keyboard(&mut self, ui: &Ui) {
        if ui.ctx().egui_wants_keyboard_input() { return; }
        let pressed = |key| ui.input(|i| i.key_pressed(key) && !i.modifiers.any());
        for (key, action) in [
            (Key::Z, UserAction::Previous), (Key::X, UserAction::Play), (Key::C, UserAction::TogglePause),
            (Key::V, UserAction::Stop), (Key::B, UserAction::Next), (Key::Space, UserAction::TogglePause),
        ] {
            if pressed(key) { self.send(action); }
        }
        if pressed(Key::L) { self.library.toggle(); }
        // The rest of the keys are for the list of the library
        if self.library.open && self.library.focused { return; }
        if pressed(Key::ArrowUp) { self.send(UserAction::SetVolume((self.view.volume + 5).min(100))); }
        if pressed(Key::ArrowDown) { self.send(UserAction::SetVolume((self.view.volume - 5).max(0))); }
        if self.view.duration > 0.0 {
            if pressed(Key::ArrowLeft) { self.send(UserAction::Seek((self.view.seconds - 5.0).max(0.0))); }
            if pressed(Key::ArrowRight) { self.send(UserAction::Seek((self.view.seconds + 5.0).min(self.view.duration))); }
        }
        if pressed(Key::Delete) && !self.selection.is_empty() { self.remove_selected(); }
        if pressed(Key::Enter) {
            if let Some(index) = self.selection.first() { self.send(UserAction::PlayPosition(*index)); }
        }
        if ui.input(|i| i.modifiers.command && i.key_pressed(Key::A)) {
            self.selection = (0..self.view.queue_len).collect();
        }
    }

    fn update_view(&mut self) {
        let rows = self.visible_rows;
        // If the engine is writing right now, the previous copy is good for one more frame
        let Ok(state) = self.state.try_read() else { return };
        self.view = View::read(&state, self.first_row, rows, &self.selection);
        drop(state);
        self.selection.retain(|i| *i < self.view.queue_len);
        // Keep the current song in sight when it changes
        if self.view.queue_position != self.followed_position {
            self.followed_position = self.view.queue_position;
            if let Some(position) = self.view.queue_position {
                if position < self.first_row || position >= self.first_row + rows {
                    self.first_row = position.saturating_sub(rows / 2).min(self.view.queue_len.saturating_sub(rows));
                }
            }
        }
    }
}

impl Player {
    pub fn ui(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        if self.state.try_read().is_ok_and(|state| state.should_quit) {
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }
        while let Ok(request) = self.requested.try_recv() { self.attend(&ctx, request); }
        if self.hidden { return; }
        let position = ctx.input(|i| i.viewport().outer_rect.filter(|_| i.viewport().minimized != Some(true)));
        if let Some(area) = position { self.position = Some(area.min); }
        self.install_dropped(&ctx);
        self.update_view();

        let elapsed = self.last_frame.elapsed().as_secs_f32().min(0.5);
        self.last_frame = Instant::now();
        let playing = self.view.playback == PlaybackState::Playing;
        self.spectrum.update(playing.then_some(&*self.tap), elapsed);

        if self.sprites.is_empty() { self.load_textures(&ctx); }
        if self.library.open != self.library_shown {
            self.library_shown = self.library.open;
            self.window.may_reopen = true;
            if !self.shows_classic() {
                let [whole, smallest] = self.whole_size();
                self.window.resize_free(&ctx, smallest, whole);
            }
        }
        let canvas = if self.shows_classic() { self.fit_window(&ctx, ui.max_rect()) } else { self.free_window(&ctx, ui.max_rect()) };
        self.keyboard(ui);
        let scrolling = if self.shows_classic() { self.classic_window(ui, canvas) } else { self.modern_window(ui, canvas) };
        if let Some(problem) = self.problem.clone() {
            egui::Window::new("Skin").collapsible(false).resizable(false).show(&ctx, |ui| {
                ui.label(problem);
                if ui.button("Close").clicked() { self.problem = None; }
            });
        }

        // The analyzer needs a fluid animation; otherwise only the title moves
        if playing || !self.spectrum.is_still() {
            ctx.request_repaint_after(Duration::from_millis(33));
        } else if scrolling {
            ctx.request_repaint_after(Duration::from_millis(220));
        }
    }
}

impl Player {
    /// Returns whether the title is moving
    fn classic_window(&mut self, ui: &mut Ui, canvas: Canvas) -> bool {
        let focused = ui.input(|i| i.viewport().focused.unwrap_or(true));
        let (equalizer, playlist) = (self.show_equalizer, self.show_playlist);
        self.main_window(ui, canvas, focused);
        if equalizer { self.equalizer_window(ui, canvas.below(PANEL_HEIGHT), focused); }
        if playlist {
            let top = if equalizer { 2 * PANEL_HEIGHT } else { PANEL_HEIGHT };
            self.playlist_window(ui, canvas.below(top), focused);
        }
        if self.library.open {
            let panels = self.panels();
            let below = panels.height() - if playlist { panels.height() } else if equalizer { 2 * PANEL_HEIGHT } else { PANEL_HEIGHT };
            if below > 0 {
                let color = controls::color(self.skin.window.window_bg);
                ui.painter().rect_filled(canvas.rect(0, panels.height() - below, PANEL_WIDTH, below), 0.0, color);
            }
            self.show_library(ui, canvas.at(PANEL_WIDTH, 0), panels.height(), playlist);
        }
        self.view.title.chars().count() > TITLE_COLUMNS
    }

    fn show_library(&mut self, ui: &mut Ui, canvas: Canvas, height: u32, corner: bool) {
        let look = Look { sprites: &self.sprites, skin: &self.skin };
        self.library.show(ui, canvas, height, corner, &self.state, &self.actions, look);
    }
}

/// Contents of a menu that may not fit in the window
fn scroll_menu(ui: &mut Ui, contents: impl FnOnce(&mut Ui)) {
    let height = ui.ctx().content_rect().height() * 0.8;
    egui::ScrollArea::vertical().max_height(height).show(ui, contents);
}

/// Catmull-Rom curve between `b` and `c`
fn spline(a: f32, b: f32, c: f32, d: f32, t: f32) -> f32 {
    0.5 * (2.0 * b + (c - a) * t + (2.0 * a - 5.0 * b + 4.0 * c - d) * t * t + (3.0 * b - a - 3.0 * c + d) * t * t * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_titles_go_round_and_short_ones_stay() {
        assert_eq!(marquee("Short", 7), "Short");
        let long = "x".repeat(TITLE_COLUMNS) + "end";
        assert_eq!(marquee(&long, 3).chars().count(), TITLE_COLUMNS);
        assert!(marquee(&long, 3).ends_with("end"));
        assert_eq!(marquee(&long, 0), marquee(&long, long.chars().count() + 7));
    }

    #[test]
    fn sliders_and_decibels_match() {
        assert_eq!((slider_to_db(0.0), slider_to_db(0.51), slider_to_db(1.0)), (-20.0, 0.0, 20.0));
        for db in [-20.0, -5.0, 0.0, 7.5, 20.0] {
            assert_eq!(slider_to_db(db_to_slider(db)), db);
        }
    }
}
