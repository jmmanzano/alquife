//! The player with the look of the library: a window of any size with the frame, buttons and
//! colors that Winamp skins have for its media library, and texts that can be read.

use super::*;
use crate::gui::controls::{TitleButton, color, font, Face, Icon, Pane, BUTTON_HEIGHT, SCROLL_WIDTH};

const TITLE: &str = "Alquife";
const DEFAULT_SIZE: (u32, u32) = (350, 350);
/// Everything fits, with four songs and the equalizer open
pub const SMALLEST: (u32, u32) = (335, 310);
const LARGEST: u32 = 4000;
/// Margins inside the frame
const LEFT: u32 = 13;
const RIGHT: u32 = 11;
/// Where the equalizer and the playlist start
const TOP: u32 = 107;
const EQUALIZER_HEIGHT: u32 = 101;
/// Room for the equalizer sliders, whose handles are as tall as a button
const BAND_HEIGHT: u32 = 70;
/// Speed of a long title, in skin pixels per second
const TITLE_SPEED: f32 = 18.0;

pub fn valid_size(width: u32, height: u32) -> (u32, u32) {
    if width == 0 || height == 0 { return DEFAULT_SIZE; }
    (width.clamp(SMALLEST.0, LARGEST), height.clamp(SMALLEST.1, LARGEST))
}

fn frequency_name(hz: u32) -> String {
    if hz >= 1000 { format!("{}k", hz / 1000) } else { hz.to_string() }
}

/// Shares out the width of the window: the library takes the changes, down to its smallest size
fn split(whole: u32, player: u32) -> (u32, u32) {
    let library = whole.saturating_sub(player).max(library::SMALLEST_WIDTH);
    (whole - library, library)
}

impl Player {
    /// Size of the window with the library, and the smallest one it can have
    pub(super) fn whole_size(&self) -> [(u32, u32); 2] {
        if !self.library.open { return [self.size, SMALLEST]; }
        [(self.size.0 + self.library.width, self.size.1), (SMALLEST.0 + library::SMALLEST_WIDTH, SMALLEST.1)]
    }

    pub(super) fn free_window(&mut self, ctx: &egui::Context, area: Rect) -> Canvas {
        let before = self.size;
        let [mut whole, smallest] = self.whole_size();
        self.window.update_free(ctx, self.scale, smallest, &mut whole);
        self.size = whole;
        if self.library.open { (self.size.0, self.library.width) = split(whole.0, before.0); }
        if self.size != before { self.height_changed = Some(Instant::now()); }
        if let Some(changed) = self.height_changed {
            if changed.elapsed() > Duration::from_millis(500) {
                self.height_changed = None;
                self.change(ConfigChange::WindowSize(self.size.0, self.size.1));
            } else {
                ctx.request_repaint_after(Duration::from_millis(550));
            }
        }
        self.save_unit();
        Canvas { origin: area.min, unit: self.window.unit }
    }

    /// Open the window again so that it has the same contents with another size
    pub(super) fn rescale(&mut self, ctx: &egui::Context) {
        let screen = ctx.pixels_per_point();
        let scale = if self.scale == 0 { self.window.automatic_scale() } else { self.scale };
        self.window.unit = (scale as f32 * screen).round().max(1.0) / screen;
        self.window.reopen_now(ctx);
    }

    /// Returns whether the title is moving
    pub(super) fn modern_window(&mut self, ui: &mut Ui, canvas: Canvas) -> bool {
        let (skin, sprites) = (self.skin.clone(), self.sprites.clone());
        let look = Look { sprites: &sprites, skin: &skin };
        let pane = Pane { id: "player", canvas, look, colors: &skin.window };
        match pane.window(ui, TITLE, self.size, !self.library.open, true) {
            Some(TitleButton::Close) => ui.ctx().send_viewport_cmd(ViewportCommand::Close),
            Some(TitleButton::Minimize) => self.minimize(ui.ctx()),
            None => {}
        }
        let scrolling = self.display(ui, pane);
        self.transport(ui, pane);
        let mut top = TOP;
        if self.show_equalizer {
            self.equalizer(ui, pane, top);
            top += EQUALIZER_HEIGHT;
        }
        self.songs(ui, pane, top);
        if self.library.open {
            self.show_library(ui, canvas.at(self.size.0, 0), self.size.1, true);
            self.divider(ui, canvas);
        }
        scrolling
    }

    /// Border between the player and the library, to change the width of both
    fn divider(&mut self, ui: &mut Ui, canvas: Canvas) {
        // The corner of the player is not that of the window, but it looks like it can be dragged
        let areas = [(self.size.0 - 5, 20, 10, self.size.1 - 34), (self.size.0 - 20, self.size.1 - 14, 20, 14)];
        let pointer = areas.into_iter().enumerate().find_map(|(i, (x, y, width, height))| {
            let response = ui.interact(canvas.rect(x, y, width, height), Id::unique(("divider", i)), Sense::drag())
                .on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
            response.interact_pointer_pos().filter(|_| response.dragged())
        });
        let Some(pointer) = pointer else { return };
        let whole = self.size.0 + self.library.width;
        let player = ((pointer.x - canvas.origin.x) / canvas.unit).round().max(0.0) as u32;
        let player = player.clamp(SMALLEST.0, (whole - library::SMALLEST_WIDTH).max(SMALLEST.0));
        if player == self.size.0 { return; }
        (self.size.0, self.library.width) = (player, whole - player);
        self.height_changed = Some(Instant::now());
    }

    /// Time, analyzer, title, volume and position
    fn display(&mut self, ui: &mut Ui, pane: Pane) -> bool {
        let canvas = pane.canvas;
        let right = self.size.0 - RIGHT;
        let text = color(pane.colors.item_text);
        let active = self.view.playback != PlaybackState::Stopped;
        let (position, seconds) = self.shown_position();

        pane.sunken(ui, (LEFT, 23, 96, 43));
        if active {
            let time = short_duration(seconds as i64);
            let size = if time.len() > 5 { 14.0 } else { 19.0 };
            ui.painter().text(canvas.point(LEFT + 90, 35), egui::Align2::RIGHT_CENTER, time, egui::FontId::proportional(size * canvas.unit), text);
        }
        let icon = match self.view.playback {
            PlaybackState::Playing => Icon::Play,
            PlaybackState::Paused => Icon::Pause,
            PlaybackState::Stopped => Icon::Stop,
        };
        pane.icon(ui, (LEFT + 7, 30), icon, text);
        // The analyzer is drawn where the classic player has it: from (24, 43) to (100, 59)
        let corner = canvas.point(LEFT + 10, 47) - vec2(24.0, 43.0) * canvas.unit;
        self.analyzer(ui, Canvas { origin: corner, ..canvas });

        let x = LEFT + 101;
        let width = right - x;
        pane.sunken(ui, (x, 23, width, 15));
        let area = canvas.rect(x + 4, 24, width - 8, 13);
        let painter = ui.painter().with_clip_rect(area);
        let title = painter.layout_no_wrap(self.view.title.clone(), font(canvas), text);
        let scrolling = title.size().x > area.width();
        let place = |shift: f32| pos2(area.left() - shift, area.center().y - title.size().y / 2.0);
        if scrolling {
            let turn = title.size().x + 30.0 * canvas.unit;
            let shift = (self.started.elapsed().as_secs_f32() * TITLE_SPEED * canvas.unit) % turn;
            for start in [shift, shift - turn] { painter.galley(place(start), title.clone(), text); }
        } else {
            painter.galley(place(0.0), title.clone(), text);
        }

        let mut facts = Vec::new();
        if active {
            facts.extend(self.view.kbps.map(|kbps| format!("{kbps} kbps")));
            facts.extend(self.view.khz.map(|khz| format!("{khz} kHz")));
            facts.extend(match self.view.channels { 0 => None, 1 => Some("mono".to_string()), _ => Some("stereo".to_string()) });
        }
        pane.label(ui, (x, 39, width, 12), &facts.join("   "));

        pane.label(ui, (x, 52, 20, 14), "Vol");
        let room = width - 20 - 24;
        let volume_width = room * 3 / 5;
        let (response, volume) = pane.slider(ui, "volume", (x + 20, 52, volume_width), Some(self.view.volume as f32 / 100.0));
        response.on_hover_text(format!("Volume: {}%", self.view.volume));
        self.move_volume(volume);
        pane.label(ui, (x + 24 + volume_width, 52, 20, 14), "Bal");
        let (response, balance) = pane.slider(ui, "balance", (right - (room - volume_width), 52, room - volume_width), Some((self.balance + 1.0) / 2.0));
        response.on_hover_text("Balance");
        self.move_balance(balance);

        let (response, value) = pane.slider(ui, "position", (LEFT, 70, right - LEFT), position);
        if position.is_some() { self.move_position(&response, value); } else { self.seeking = None; }
        scrolling
    }

    fn transport(&mut self, ui: &mut Ui, pane: Pane) {
        const ROW: u32 = 88;
        for (i, (name, icon, action)) in [
            ("Previous", Icon::Previous, UserAction::Previous), ("Play", Icon::Play, UserAction::Play),
            ("Pause", Icon::Pause, UserAction::TogglePause), ("Stop", Icon::Stop, UserAction::Stop), ("Next", Icon::Next, UserAction::Next),
        ].into_iter().enumerate() {
            let response = pane.button_response(ui, name, (LEFT + i as u32 * 23, ROW, 22), Face::Icon(icon), true);
            if response.on_hover_text(name).clicked() { self.send(action); }
        }
        let mut x = LEFT + 5 * 23 + 3;
        let mut button = |ui: &mut Ui, name: &str, width: u32, face: Face| {
            let response = pane.button_response(ui, name, (x, ROW, width), face, true);
            x += width + 1;
            response
        };
        if button(ui, "library", 44, Face::Switch("Library", self.library.open)).clicked() { self.library.toggle(); }
        if button(ui, "shuffle", 38, Face::Text("Shuffle")).on_hover_text("Shuffle the queue").clicked() {
            self.selection.clear();
            self.send(UserAction::ShuffleQueue);
        }
        if button(ui, "repeat", 45, Face::Switch("Repeat", self.view.repeat)).clicked() {
            self.change(ConfigChange::Repeat(!self.view.repeat));
        }
        if button(ui, "equalizer", 28, Face::Switch("EQ", self.show_equalizer)).on_hover_text("Equalizer").clicked() {
            self.toggle_equalizer();
        }
        let menu = pane.button_response(ui, "menu", (self.size.0 - RIGHT - 34, ROW, 34), Face::Text("Menu"), true);
        self.main_menu(&menu);
    }

    fn equalizer(&mut self, ui: &mut Ui, pane: Pane, top: u32) {
        let canvas = pane.canvas;
        let right = self.size.0 - RIGHT;
        let preset = self.view.presets.get(self.view.preset).cloned().unwrap_or_default();
        pane.header(ui, (LEFT, top, right - LEFT, 12), &format!("Equalizer: {preset}"), "");
        let top = top + 15;
        let on = self.view.equalizer_on;
        if pane.button_response(ui, "equalizer on", (LEFT, top, 44), Face::Switch("On", on), true).clicked() {
            self.send(UserAction::SetEqualizerEnabled(!on));
        }
        let presets = pane.button_response(ui, "presets", (LEFT, top + BUTTON_HEIGHT + 3, 44), Face::Text("Presets"), true);
        self.presets_menu(&presets);

        let (bands, preamp) = self.shown_bands();
        let start = LEFT + 50;
        let step = (right - start) / 11;
        let levels = |db: f32| (db_to_slider(db).clamp(0.0, 1.0) * (BAND_HEIGHT - BUTTON_HEIGHT) as f32).round() as u32;
        for i in 0..11 {
            // The preamp is a little apart from the bands
            let x = if i == 0 { start } else { right - (11 - i as u32) * step + (step - 14) / 2 };
            let area = canvas.rect(x, top, 14, BAND_HEIGHT);
            let response = ui.interact(area, Id::unique(("equalizer band", i)), Sense::click_and_drag());
            let travel = (BAND_HEIGHT - BUTTON_HEIGHT) as f32;
            let from_top = response.interact_pointer_pos()
                .map(|pointer| ((pointer.y - area.top()) / canvas.unit - BUTTON_HEIGHT as f32 / 2.0) / travel);
            let db = if i == 0 { preamp } else { bands[i - 1] };
            let level = levels(db);
            pane.sunken(ui, (x + 4, top, 6, BAND_HEIGHT));
            // Green below and red above, like Winamp, with the colors of the analyzer
            let shade = 17 - (level * 15 / (BAND_HEIGHT - BUTTON_HEIGHT)) as usize;
            let fill = color(pane.look.skin.vis_colors[shade]).gamma_multiply(if on { 1.0 } else { 0.4 });
            ui.painter().rect_filled(canvas.rect(x + 5, top + BAND_HEIGHT - 1 - level, 4, level), 0.0, fill);
            pane.handle(ui, (x, top + BAND_HEIGHT - BUTTON_HEIGHT - level), response.is_pointer_button_down_on());
            let name = if i == 0 { "Pre".to_string() } else { frequency_name(EQ_BANDS_HZ[i - 1]) };
            let below = canvas.rect(x, top + BAND_HEIGHT, 14, 12).center();
            ui.painter().text(below, egui::Align2::CENTER_CENTER, name, egui::FontId::proportional(8.0 * canvas.unit), color(pane.colors.window_text));
            self.move_band(response, i, db, from_top);
        }
    }

    fn songs(&mut self, ui: &mut Ui, pane: Pane, top: u32) {
        let canvas = pane.canvas;
        let (right, bottom) = (self.size.0 - RIGHT, self.size.1 - 17);
        let count = match self.view.queue_len { 1 => "1 song".to_string(), count => format!("{count} songs") };
        let times = if self.selection.is_empty() {
            short_duration(self.view.total_seconds)
        } else {
            format!("{} / {}", short_duration(self.view.selected_seconds), short_duration(self.view.total_seconds))
        };
        pane.header(ui, (LEFT, top, right - LEFT, 12), &format!("Playlist: {count}"), &times);
        let (list_top, list_height) = (top + 12, bottom - BUTTON_HEIGHT - 4 - top - 12);
        let list_width = right - LEFT - SCROLL_WIDTH;
        pane.sunken(ui, (LEFT, list_top, list_width, list_height));
        let rows = ((list_height - 2) / ROW_HEIGHT) as usize;
        self.visible_rows = rows;
        let last_first = self.view.queue_len.saturating_sub(rows);

        let (mut play, mut clicked) = (None, None);
        for (line, (index, name, duration)) in self.view.rows.iter().take(rows).enumerate() {
            let area = canvas.rect(LEFT + 1, list_top + 1 + line as u32 * ROW_HEIGHT, list_width - 2, ROW_HEIGHT);
            let response = ui.interact(area, Id::unique(("song", line)), Sense::click());
            pane.row_text(ui, area, name, duration, 0, self.selection.contains(index), self.view.queue_position == Some(*index));
            if response.double_clicked() { play = Some(*index); } else if response.clicked() { clicked = Some(*index); }
        }
        if let Some(index) = clicked { self.select(ui, index); }
        if let Some(index) = play { self.send(UserAction::PlayPosition(index)); }
        if self.view.queue_len == 0 {
            let center = canvas.rect(LEFT, list_top, list_width, list_height).center();
            ui.painter().text(center, egui::Align2::CENTER_CENTER, "Add music from the library", font(canvas), color(pane.colors.item_text));
        }
        if ui.rect_contains_pointer(canvas.rect(LEFT, list_top, right - LEFT, list_height)) {
            let wheel = ui.input(|i| i.smooth_scroll_delta.y);
            self.wheel(wheel / (ROW_HEIGHT as f32 * canvas.unit), last_first);
        }
        self.first_row = self.first_row.min(last_first);
        pane.scroll_bar(ui, "playlist", (right - SCROLL_WIDTH, list_top, list_height), &mut self.first_row, last_first);

        let mut x = LEFT;
        let [add, remove, select, more] = ["Add", "Remove", "Select", "More"].map(|name| {
            let response = pane.button_response(ui, ("playlist", name), (x, bottom - BUTTON_HEIGHT, 47), Face::Text(name), true);
            x += 50;
            response
        });
        if add.on_hover_text("Add from the library").clicked() { self.library.open(); }
        self.song_menus(&remove, &select, &more);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_sizes_are_always_valid() {
        assert_eq!(valid_size(0, 500), DEFAULT_SIZE);
        assert_eq!(valid_size(1, 1), SMALLEST);
        assert_eq!(valid_size(400, 500), (400, 500));
        assert_eq!(valid_size(u32::MAX, u32::MAX), (LARGEST, LARGEST));
    }

    #[test]
    fn the_library_takes_the_changes_of_width() {
        assert_eq!(split(350 + 340, 350), (350, 340));
        assert_eq!(split(900, 350), (350, 550));
        // Too narrow for both
        assert_eq!(split(SMALLEST.0 + library::SMALLEST_WIDTH, 350), (SMALLEST.0, library::SMALLEST_WIDTH));
    }

    #[test]
    fn the_smallest_window_shows_songs_with_the_equalizer_open() {
        let list = SMALLEST.1 - 17 - BUTTON_HEIGHT - 4 - (TOP + EQUALIZER_HEIGHT) - 12;
        assert!((list - 2) / ROW_HEIGHT >= 4, "{list}");
    }
}
