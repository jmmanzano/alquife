//! Controls of the windows, drawn with gen.bmp and genex.bmp of the skin.

use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Id, Rect, Sense, Stroke, Ui, ViewportCommand};

use super::layout::{self, Blit};
use super::skin::{Rgb, Sheet, Skin, WindowStyle};
use super::sprites::{Canvas, Sprites};

pub const ROW_HEIGHT: u32 = 13;
pub const SCROLL_WIDTH: u32 = 14;
pub const BUTTON_HEIGHT: u32 = 15;
const FONT_SIZE: f32 = 9.5;
/// Of scroll bars and sliders
const HANDLE_LENGTH: u32 = 28;

/// The skin and the size of its pixels
#[derive(Clone, Copy)]
pub struct Look<'a> {
    pub sprites: &'a Sprites,
    pub skin: &'a Skin,
}

pub fn color([r, g, b]: Rgb) -> Color32 {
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

pub fn font(canvas: Canvas) -> FontId {
    FontId::proportional(FONT_SIZE * canvas.unit)
}

/// Controls of the window, drawn with the skin
#[derive(Clone, Copy)]
pub struct Pane<'a> {
    /// Tells apart the controls with the same name in different panels
    pub id: &'static str,
    pub canvas: Canvas,
    pub look: Look<'a>,
    pub colors: &'a WindowStyle,
}

pub type Area = (u32, u32, u32, u32);

impl Pane<'_> {
    fn paint(&self, ui: &Ui, blits: impl IntoIterator<Item = Blit>) {
        self.look.sprites.paint(ui, self.canvas, blits);
    }

    /// Frame of a panel, whose title moves the window. `corner` is whether its corner is the one
    /// of the window, to resize it, and `minimize` whether it has that button.
    /// Returns the button pressed.
    pub fn window(&self, ui: &mut Ui, title: &str, (width, height): (u32, u32), corner: bool, minimize: bool) -> Option<TitleButton> {
        let id = self.id;
        let canvas = self.canvas;
        let focused = ui.input(|i| i.viewport().focused.unwrap_or(true));
        ui.painter().rect_filled(canvas.rect(0, 0, width, height), 0.0, color(self.colors.window_bg));
        self.paint(ui, layout::window_frame(focused, (width, height), title, &self.look.skin.letters));
        if self.look.skin.letters.is_empty() {
            let center = canvas.rect(0, 0, width, 14).center();
            ui.painter().text(center, Align2::CENTER_CENTER, title, font(canvas), color(self.colors.window_text));
        }
        let bar = ui.interact(canvas.rect(0, 0, width, 14), Id::unique((id, "title")), Sense::drag());
        if bar.drag_started() { ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag); }
        let close = ui.interact(canvas.rect(width - 11, 3, 9, 9), Id::unique((id, "close")), Sense::click());
        if close.is_pointer_button_down_on() {
            self.paint(ui, [Blit { sheet: Sheet::Gen, src: (148, 42), size: (9, 9), dst: (width - 11, 3) }]);
        }
        if close.clicked() { return Some(TitleButton::Close); }
        if corner {
            let grip = ui.interact(canvas.rect(width - 20, height - 14, 20, 14), Id::unique((id, "resize")), Sense::drag())
                .on_hover_cursor(egui::CursorIcon::ResizeNwSe);
            if grip.drag_started() { ui.ctx().send_viewport_cmd(ViewportCommand::BeginResize(egui::ResizeDirection::SouthEast)); }
        }
        if !minimize { return None; }
        // The media library of Winamp could not be minimized: use the button of its main window
        let minimize = ui.interact(canvas.rect(width - 21, 3, 9, 9), Id::unique((id, "minimize")), Sense::click());
        let row = if minimize.is_pointer_button_down_on() { 9 } else { 0 };
        self.paint(ui, [Blit { sheet: Sheet::TitleBar, src: (9, row), size: (9, 9), dst: (width - 21, 3) }]);
        minimize.on_hover_text("Minimize").clicked().then_some(TitleButton::Minimize)
    }

    pub fn sunken(&self, ui: &Ui, (x, y, width, height): Area) {
        ui.painter().rect_filled(self.canvas.rect(x, y, width, height), 0.0, color(self.colors.divider));
        ui.painter().rect_filled(self.canvas.rect(x + 1, y + 1, width - 2, height - 2), 0.0, color(self.colors.item_bg));
    }

    pub fn label(&self, ui: &Ui, (x, y, width, height): Area, text: &str) {
        let area = self.canvas.rect(x, y, width, height);
        ui.painter().with_clip_rect(area).text(area.left_center(), Align2::LEFT_CENTER, text, font(self.canvas), color(self.colors.window_text));
    }

    pub fn header(&self, ui: &Ui, (x, y, width, height): Area, text: &str, detail: &str) {
        let area = self.canvas.rect(x, y, width, height);
        ui.painter().rect_filled(area, 0.0, color(self.colors.header_bg));
        let text_color = color(self.colors.header_text);
        let gap = vec2(4.0 * self.canvas.unit, 0.0);
        ui.painter().text(area.left_center() + gap, Align2::LEFT_CENTER, text, font(self.canvas), text_color);
        let end = area.right_center() - gap - vec2(SCROLL_WIDTH as f32 * self.canvas.unit, 0.0);
        ui.painter().text(end, Align2::RIGHT_CENTER, detail, font(self.canvas), text_color);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn row_text(&self, ui: &Ui, area: Rect, name: &str, detail: &str, indent: u32, selected: bool, current: bool) {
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
    pub fn arrow(&self, ui: &Ui, area: Rect, open: bool, selected: bool) {
        let fill = color(if selected { self.colors.selected_text } else { self.colors.item_text });
        let canvas = Canvas { origin: area.min, unit: self.canvas.unit };
        for i in 0..3 {
            let piece = if open { canvas.rect(3 + i, 5 + i, 5 - 2 * i, 1) } else { canvas.rect(4 + i, 4 + i, 1, 5 - 2 * i) };
            ui.painter().rect_filled(piece, 0.0, fill);
        }
    }

    pub fn button(&self, ui: &mut Ui, (x, y): (u32, u32), width: u32, name: &str, enabled: bool) -> bool {
        self.button_response(ui, name, (x, y, width), Face::Text(name), enabled).clicked()
    }

    /// Vertical bar for a list where `last_first` is the last row that can be the first visible
    pub fn scroll_bar(&self, ui: &mut Ui, id: &str, (x, y, height): (u32, u32, u32), first_row: &mut usize, last_first: usize) {
        let canvas = self.canvas;
        ui.painter().rect_filled(canvas.rect(x, y, SCROLL_WIDTH, height), 0.0, color(self.colors.scroll_bg));
        for (name, src, top) in [("up", 0, y), ("down", 14, y + height - 14)] {
            let response = ui.interact(canvas.rect(x, top, SCROLL_WIDTH, 14), Id::unique((id, name)), Sense::click());
            let pressed = if response.is_pointer_button_down_on() { 28 } else { 0 };
            self.paint(ui, [Blit { sheet: Sheet::GenEx, src: (src + pressed, 31), size: (14, 14), dst: (x, top) }]);
            if response.clicked() {
                *first_row = if src == 0 { first_row.saturating_sub(1) } else { (*first_row + 1).min(last_first) };
            }
        }
        let Some(travel) = (height - 28).checked_sub(HANDLE_LENGTH).filter(|_| last_first > 0) else { return };
        let bar = ui.interact(canvas.rect(x, y + 14, SCROLL_WIDTH, height - 28), Id::unique((id, "scroll")), Sense::click_and_drag());
        if let Some(pointer) = bar.interact_pointer_pos() {
            let position = ((pointer.y - canvas.point(0, y + 14).y) / canvas.unit - HANDLE_LENGTH as f32 / 2.0) / travel.max(1) as f32;
            *first_row = (position.clamp(0.0, 1.0) * last_first as f32).round() as usize;
        }
        let at = (*first_row as f32 / last_first as f32 * travel as f32).round() as u32;
        let column = if bar.is_pointer_button_down_on() { 70 } else { 56 };
        self.paint(ui, [Blit { sheet: Sheet::GenEx, src: (column, 31), size: (SCROLL_WIDTH, HANDLE_LENGTH), dst: (x, y + 14 + at) }]);
    }

    pub fn field(&self, ui: &mut Ui, name: &str, area: Area, value: &mut String, hidden: bool) -> egui::Response {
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
        ui.put(self.canvas.rect(x + 3, y + 1, width - 6, height - 2), edit)
    }

    /// Button that opens a menu or is identified by something other than its name
    pub fn button_response(&self, ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug, area: (u32, u32, u32), face: Face, enabled: bool) -> egui::Response {
        let (x, y, width) = area;
        let area = self.canvas.rect(x, y, width, BUTTON_HEIGHT);
        let sense = if enabled { Sense::click() } else { Sense::hover() };
        let response = ui.interact(area, Id::unique((self.id, "window button", id)), sense);
        let held = enabled && response.is_pointer_button_down_on();
        let on = matches!(face, Face::Switch(_, true));
        ui.painter().rect_filled(area, 0.0, color(self.colors.header_bg));
        self.paint(ui, layout::window_button(held || on, (x, y), width));
        let shift = if held { 1 } else { 0 };
        let text = color(self.colors.button_text).gamma_multiply(if enabled { 1.0 } else { 0.45 });
        let canvas = Canvas { origin: self.canvas.point(x + shift, y + shift), ..self.canvas };
        let name = |name: &str, left: u32| {
            let area = canvas.rect(left, 0, width - left, BUTTON_HEIGHT);
            ui.painter().with_clip_rect(area).text(area.center(), Align2::CENTER_CENTER, name, font(canvas), text);
        };
        match face {
            Face::Text(text) => name(text, 0),
            Face::Switch(text, on) => {
                name(text, 6);
                // Light like those of the player: the colors of a low bar of the analyzer
                let light = color(self.look.skin.vis_colors[14]);
                let light = if on { light } else { light.lerp_to_gamma(Color32::BLACK, 0.65) };
                ui.painter().rect_filled(canvas.rect(5, 6, 3, 3), 0.0, light);
            }
            Face::Icon(icon) => paint_icon(ui, canvas.at((width - 9) / 2, 3), icon, text),
        }
        response
    }

    pub fn icon(&self, ui: &Ui, (x, y): (u32, u32), icon: Icon, fill: Color32) {
        paint_icon(ui, self.canvas.at(x, y), icon, fill);
    }

    /// Handle of a vertical slider: a small button with a line
    pub fn handle(&self, ui: &Ui, (x, y): (u32, u32), held: bool) {
        ui.painter().rect_filled(self.canvas.rect(x, y, 14, BUTTON_HEIGHT), 0.0, color(self.colors.header_bg));
        self.paint(ui, layout::window_button(held, (x, y), 14));
        ui.painter().rect_filled(self.canvas.rect(x + 4, y + 7, 6, 1), 0.0, color(self.colors.button_text));
    }

    /// Horizontal slider with the handle of the skin. Returns the value while it is moved.
    /// Without `value` it is empty and does nothing.
    pub fn slider(&self, ui: &mut Ui, id: &str, (x, y, width): (u32, u32, u32), value: Option<f32>) -> (egui::Response, Option<f32>) {
        let canvas = self.canvas;
        let sense = if value.is_some() { Sense::click_and_drag() } else { Sense::hover() };
        let response = ui.interact(canvas.rect(x, y, width, 14), Id::unique((id, "slider")), sense);
        self.sunken(ui, (x, y + 4, width, 6));
        let travel = width - HANDLE_LENGTH;
        let moved = response.interact_pointer_pos().filter(|_| value.is_some()).map(|pointer| {
            (((pointer.x - canvas.point(x, y).x) / canvas.unit - HANDLE_LENGTH as f32 / 2.0) / travel as f32).clamp(0.0, 1.0)
        });
        if let Some(value) = moved.or(value) {
            let at = (value.clamp(0.0, 1.0) * travel as f32).round() as u32;
            ui.painter().rect_filled(canvas.rect(x + 1, y + 5, at + 2, 4), 0.0, color(self.colors.selected_bg));
            let row = if response.is_pointer_button_down_on() { 45 } else { 31 };
            ui.painter().rect_filled(canvas.rect(x + at, y, HANDLE_LENGTH, 14), 0.0, color(self.colors.header_bg));
            self.paint(ui, [Blit { sheet: Sheet::GenEx, src: (84, row), size: (HANDLE_LENGTH, 14), dst: (x + at, y) }]);
        }
        (response, moved)
    }
}

fn paint_icon(ui: &Ui, canvas: Canvas, icon: Icon, fill: Color32) {
    for (column, row, height) in icon.columns() {
        ui.painter().rect_filled(canvas.rect(column, row, 1, height), 0.0, fill);
    }
}

/// Buttons in the title bar of a window
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TitleButton { Minimize, Close }

/// What a button shows
#[derive(Clone, Copy)]
pub enum Face<'a> {
    Text(&'a str),
    /// Text and a light that says whether it is on
    Switch(&'a str, bool),
    Icon(Icon),
}

#[derive(Clone, Copy)]
pub enum Icon { Previous, Play, Pause, Stop, Next }

impl Icon {
    /// Vertical lines that draw it in a square of 9 pixels: column, first row and height
    fn columns(self) -> Vec<(u32, u32, u32)> {
        let forward = |from: u32| (0..5).map(move |i| (from + i, i, 9 - 2 * i));
        let bar = |from: u32, width: u32| (0..width).map(move |i| (from + i, 0, 9));
        match self {
            Icon::Previous => bar(1, 2).chain((0..5).map(|i| (3 + i, 4 - i, 1 + 2 * i))).collect(),
            Icon::Play => forward(2).collect(),
            Icon::Pause => bar(1, 2).chain(bar(6, 2)).collect(),
            Icon::Stop => (1..8).map(|i| (i, 1, 7)).collect(),
            Icon::Next => forward(1).chain(bar(6, 2)).collect(),
        }
    }
}
