//! Size of the window: always the exact size of the panels, when the system allows it.
//!
//! On Wayland winit ignores the size requests of a window that the system marks as tiled, and
//! COSMIC marks all of them. There the playlist takes up the change or, if it can't, the
//! window is opened again with the right size.

use std::time::{Duration, Instant};

use eframe::egui::{self, vec2, Vec2, ViewportCommand};

use super::layout::{PANEL_HEIGHT, PANEL_WIDTH};
use super::library;

pub const DEFAULT_PLAYLIST_HEIGHT: u32 = PANEL_HEIGHT + 58;
pub const MAX_PLAYLIST_HEIGHT: u32 = PANEL_HEIGHT + 580;

pub fn valid_playlist_height(height: u32) -> u32 {
    if height == 0 { DEFAULT_PLAYLIST_HEIGHT } else { height.clamp(PANEL_HEIGHT, MAX_PLAYLIST_HEIGHT) }
}

/// Contents of a window with the panels of Winamp
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Panels {
    pub equalizer: bool,
    /// Height of the playlist
    pub playlist: Option<u32>,
    /// Width of the library, at the right of the others, or 0
    pub library: u32,
}

impl Panels {
    pub fn height(&self) -> u32 {
        let height = top_height(self.equalizer) + self.playlist.unwrap_or(0);
        if self.library > 0 { height.max(library::SMALLEST_HEIGHT) } else { height }
    }

    /// In points
    pub fn size(&self, unit: f32) -> Vec2 {
        vec2((PANEL_WIDTH + self.library) as f32, self.height() as f32) * unit
    }
}

fn top_height(equalizer: bool) -> u32 {
    if equalizer { 2 * PANEL_HEIGHT } else { PANEL_HEIGHT }
}

/// A playlist that leaves some room for the panels of the desktop
fn highest_playlist(monitor_height: Option<f32>, equalizer: bool, unit: f32) -> u32 {
    let Some(monitor) = monitor_height else { return MAX_PLAYLIST_HEIGHT };
    let rest = (monitor * 0.92 / unit) as u32;
    rest.saturating_sub(top_height(equalizer)).clamp(PANEL_HEIGHT, MAX_PLAYLIST_HEIGHT)
}

/// What to do when the window does not have the size of the panels
#[derive(Debug, PartialEq)]
enum Mismatch {
    /// The playlist takes up the difference
    Playlist(u32),
    Reopen,
    /// Draw the panels as big as they fit
    Shrink(f32),
}

fn mismatch(current: Vec2, panels: Panels, unit: f32, screen: f32, may_reopen: bool) -> Mismatch {
    if panels.playlist.is_some() && (current.x - panels.size(unit).x).abs() <= 1.0 {
        let rest = (current.y / unit).round() - top_height(panels.equalizer) as f32;
        if (PANEL_HEIGHT as f32..=MAX_PLAYLIST_HEIGHT as f32).contains(&rest) { return Mismatch::Playlist(rest as u32); }
    }
    if may_reopen { return Mismatch::Reopen; }
    Mismatch::Shrink(fitting_unit(current, panels, screen))
}

/// Biggest skin pixel with which the panels fit in the window
fn fitting_unit(current: Vec2, panels: Panels, screen: f32) -> f32 {
    let needed = panels.size(1.0);
    let fitting = (current.x / needed.x).min(current.y / needed.y);
    (fitting * screen).floor().max(1.0) / screen
}

pub struct WindowSize {
    /// Points per skin pixel, always a whole number of screen pixels
    pub unit: f32,
    monitor: Option<Vec2>,
    first_frame: Option<Instant>,
    /// Last size and limits asked for
    wanted: Vec2,
    limits: [Vec2; 2],
    asked: Option<Instant>,
    /// The system does not let the program choose the size
    refused: bool,
    /// Once for each change made by the user, so that it never opens and closes forever
    pub may_reopen: bool,
    pub reopen: bool,
}

/// A minimized window keeps running, but on Windows it has no size worth looking at
fn is_minimized(ctx: &egui::Context) -> bool {
    ctx.input(|i| i.viewport().minimized.unwrap_or(false))
}

impl WindowSize {
    pub fn new(unit: f32) -> Self {
        Self {
            unit, monitor: None, first_frame: None, wanted: Vec2::ZERO, limits: [Vec2::ZERO; 2],
            asked: None, refused: false, may_reopen: true, reopen: false,
        }
    }

    /// A new window has been opened with the wanted size
    pub fn opened(&mut self) {
        self.first_frame = None;
        self.limits = [Vec2::ZERO; 2];
        self.asked = None;
        self.reopen = false;
    }

    pub fn automatic_scale(&self) -> u8 {
        // 1x is tiny on current screens; 2x fits in all of them and 3x only in very big ones
        if self.monitor.is_some_and(|size| size.y >= 2000.0) { 3 } else { 2 }
    }

    /// Find out the size of the skin pixels in this screen. Returns whether it is already known:
    /// the scale of the screen is only right a moment after the window is visible. Meanwhile
    /// the size used the last time is good.
    fn measure(&mut self, ctx: &egui::Context, scale: u8) -> bool {
        if self.first_frame.get_or_insert_with(Instant::now).elapsed() < Duration::from_millis(400) {
            ctx.request_repaint_after(Duration::from_millis(50));
            return false;
        }
        let (screen, monitor) = ctx.input(|i| (i.pixels_per_point(), i.viewport().monitor_size));
        if let Some(size) = monitor.filter(|size| size.y > 0.0) { self.monitor = Some(size); }
        let scale = if scale == 0 { self.automatic_scale() } else { scale };
        self.unit = (scale as f32 * screen).round().max(1.0) / screen;
        true
    }

    /// Size in skin pixels of a window that the user can resize, not smaller than `smallest`.
    /// `size` is the last one, and the one it is opened again with.
    pub fn update_free(&mut self, ctx: &egui::Context, scale: u8, smallest: (u32, u32), size: &mut (u32, u32)) {
        // The window that is closing must not change the size of the next one
        if self.reopen || is_minimized(ctx) { return; }
        let current = ctx.content_rect().size();
        let ready = self.measure(ctx, scale);
        let limit = vec2(smallest.0 as f32, smallest.1 as f32) * self.unit;
        if let Some(asked) = self.asked {
            if (current - self.wanted).abs().max_elem() <= 1.0 {
                self.refused = false;
            } else if asked.elapsed() < Duration::from_millis(300) {
                ctx.request_repaint_after(Duration::from_millis(50));
                return;
            } else {
                self.refused = true;
                self.reopen_now(ctx);
                return;
            }
            self.asked = None;
        }
        if ready && (current.x + 1.0 < limit.x || current.y + 1.0 < limit.y) && self.may_reopen {
            self.may_reopen = false;
            self.reopen_now(ctx);
            return;
        }
        if ready && self.limits[0] != limit {
            self.limits = [limit; 2];
            ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(limit));
        }
        let pixels = |points: f32| (points / self.unit + 0.01).floor() as u32;
        *size = (pixels(current.x).max(smallest.0), pixels(current.y).max(smallest.1));
    }

    /// Change the size of a window that the user can resize, because its contents have changed
    pub fn resize_free(&mut self, ctx: &egui::Context, smallest: (u32, u32), size: (u32, u32)) {
        self.may_reopen = true;
        if self.refused { return self.reopen_now(ctx); }
        let points = |(width, height): (u32, u32)| vec2(width as f32, height as f32) * self.unit;
        self.wanted = points(self.fitting(size, smallest));
        self.limits = [points(smallest); 2];
        ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(self.limits[0]));
        ctx.send_viewport_cmd(ViewportCommand::InnerSize(self.wanted));
        self.asked = Some(Instant::now());
        ctx.request_repaint();
    }

    /// Biggest window that fits in the screen with skin pixels of this size
    pub fn fitting(&self, size: (u32, u32), smallest: (u32, u32)) -> (u32, u32) {
        let Some(monitor) = self.monitor else { return size };
        let most = |points: f32| (points * 0.92 / self.unit) as u32;
        (size.0.min(most(monitor.x)).max(smallest.0), size.1.min(most(monitor.y)).max(smallest.1))
    }

    /// Close the window to open another one with the size that is wanted now
    pub fn reopen_now(&mut self, ctx: &egui::Context) {
        self.reopen = true;
        ctx.send_viewport_cmd(ViewportCommand::Close);
    }

    /// Adjust the window to the panels, or the panels to the window. Returns the size to draw
    /// each skin pixel; the height of the playlist may change.
    pub fn update(&mut self, ctx: &egui::Context, scale: u8, panels: &mut Panels) -> f32 {
        if is_minimized(ctx) { return self.unit; }
        let screen = ctx.pixels_per_point();
        let current = ctx.content_rect().size();
        if !self.measure(ctx, scale) { return fitting_unit(current, *panels, screen); }
        let unit = self.unit;

        let highest = highest_playlist(self.monitor.map(|size| size.y), panels.equalizer, unit);
        panels.playlist = panels.playlist.map(|height| height.min(highest));
        let wanted = panels.size(unit);
        let limits = match panels.playlist {
            Some(_) => [PANEL_HEIGHT, highest].map(|height| Panels { playlist: Some(height), ..*panels }.size(unit)),
            None => [wanted; 2],
        };
        let changed = wanted != self.wanted;
        let matches = (current - wanted).abs().max_elem() <= 1.0;
        if limits != self.limits {
            self.limits = limits;
            ctx.send_viewport_cmd(ViewportCommand::MaxInnerSize(limits[1]));
            ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(limits[0]));
        }
        if changed {
            self.wanted = wanted;
            if !matches {
                ctx.send_viewport_cmd(ViewportCommand::InnerSize(wanted));
                self.asked = Some(Instant::now());
            }
        }
        if matches {
            if self.asked.take().is_some() { self.refused = false; }
            return unit;
        }
        if let Some(asked) = self.asked {
            if !self.refused && asked.elapsed() < Duration::from_millis(300) {
                ctx.request_repaint_after(Duration::from_millis(50));
                return fitting_unit(current, *panels, screen);
            }
            self.refused = true;
            self.asked = None;
        }

        match mismatch(current, *panels, unit, screen, self.may_reopen) {
            Mismatch::Playlist(height) => {
                panels.playlist = Some(height);
                self.wanted = panels.size(unit);
                unit
            }
            Mismatch::Reopen => {
                self.may_reopen = false;
                self.reopen_now(ctx);
                fitting_unit(current, *panels, screen)
            }
            Mismatch::Shrink(unit) => unit,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn panels(equalizer: bool, playlist: Option<u32>) -> Panels {
        Panels { equalizer, playlist, library: 0 }
    }

    #[test]
    fn the_playlist_takes_up_the_height_that_is_left() {
        let full = panels(true, Some(174)).size(3.2);
        // The equalizer is closed and the window stays the same
        assert_eq!(mismatch(full, panels(false, Some(174)), 3.2, 1.25, true), Mismatch::Playlist(174 + PANEL_HEIGHT));
        // The system rounds the size to whole points
        assert_eq!(mismatch(full.round(), panels(true, Some(200)), 3.2, 1.25, true), Mismatch::Playlist(174));
    }

    #[test]
    fn a_window_of_the_wrong_size_is_opened_again_only_once() {
        let small = panels(true, None).size(2.0);
        assert_eq!(mismatch(small, panels(true, Some(174)), 2.0, 1.0, true), Mismatch::Reopen);
        assert_eq!(mismatch(small, panels(true, None), 3.0, 1.0, true), Mismatch::Reopen);
        assert_eq!(mismatch(small, panels(true, None), 3.0, 1.0, false), Mismatch::Shrink(2.0));
        // Never smaller than a screen pixel
        assert_eq!(mismatch(vec2(10.0, 10.0), panels(true, None), 3.0, 1.0, false), Mismatch::Shrink(1.0));
    }

    #[test]
    fn the_library_goes_at_the_right() {
        let open = Panels { library: 340, ..panels(true, Some(174)) };
        assert_eq!(open.size(1.0), vec2((PANEL_WIDTH + 340) as f32, panels(true, Some(174)).size(1.0).y));
        // The rest is not tall enough
        let small = Panels { library: 340, ..panels(false, None) };
        assert_eq!(small.height(), library::SMALLEST_HEIGHT);
        // The window still has the size without the library
        assert_eq!(mismatch(panels(true, Some(174)).size(2.0), open, 2.0, 1.0, true), Mismatch::Reopen);
        assert_eq!(mismatch(open.size(2.0) + vec2(0.0, 20.0), open, 2.0, 1.0, true), Mismatch::Playlist(184));
    }

    #[test]
    fn the_playlist_does_not_leave_the_screen() {
        assert_eq!(highest_playlist(None, true, 2.0), MAX_PLAYLIST_HEIGHT);
        assert_eq!(highest_playlist(Some(768.0), true, 2.0), 121);
        assert_eq!(highest_playlist(Some(300.0), true, 2.0), PANEL_HEIGHT);
    }

    #[test]
    fn playlist_height_is_always_valid() {
        assert_eq!(valid_playlist_height(0), DEFAULT_PLAYLIST_HEIGHT);
        assert_eq!(valid_playlist_height(50), PANEL_HEIGHT);
        assert_eq!(valid_playlist_height(150), 150);
        assert_eq!(valid_playlist_height(u32::MAX), MAX_PLAYLIST_HEIGHT);
    }

    /// One frame of a window. Returns whether it asked to be closed.
    fn frame(ctx: &egui::Context, size: Vec2, minimized: bool, update: impl Fn(&egui::Context)) -> bool {
        let screen_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size));
        let mut input = egui::RawInput { screen_rect, ..Default::default() };
        let info = egui::ViewportInfo { minimized: Some(minimized), monitor_size: Some(vec2(1920.0, 1080.0)), ..Default::default() };
        input.viewports.insert(egui::ViewportId::ROOT, info);
        let mut output = ctx.run_ui(input, |ui| update(ui.ctx()));
        output.textures_delta.clear();
        output.viewport_output.values().any(|viewport| viewport.commands.contains(&ViewportCommand::Close))
    }

    #[test]
    fn minimizing_does_not_change_or_reopen_the_window() {
        use std::cell::{Cell, RefCell};
        let ready = || RefCell::new(WindowSize { first_frame: Instant::now().checked_sub(Duration::from_secs(1)), ..WindowSize::new(2.0) });
        let ctx = egui::Context::default();

        let (window, size) = (ready(), Cell::new((400, 380)));
        let update = |ctx: &egui::Context| {
            let mut new = size.get();
            window.borrow_mut().update_free(ctx, 2, (335, 310), &mut new);
            size.set(new);
        };
        assert!(!frame(&ctx, vec2(800.0, 760.0), false, update));
        assert!(!frame(&ctx, vec2(1.0, 1.0), true, update));
        assert_eq!(size.get(), (400, 380));
        assert!(!frame(&ctx, vec2(800.0, 760.0), false, update));
        assert_eq!(size.get(), (400, 380));

        let (window, height) = (ready(), Cell::new(116));
        let update = |ctx: &egui::Context| {
            let mut new = panels(true, Some(height.get()));
            window.borrow_mut().update(ctx, 2, &mut new);
            height.set(new.playlist.unwrap());
        };
        let whole = panels(true, Some(116)).size(2.0);
        assert!(!frame(&ctx, whole, false, update));
        assert!(!frame(&ctx, vec2(1.0, 1.0), true, update));
        assert!(!frame(&ctx, whole, false, update));
        assert_eq!(height.get(), 116);
    }
}
