//! Draws pieces of the skin on the screen.

use std::collections::HashMap;

use eframe::egui::{self, pos2, vec2, Color32, Pos2, Rect, Ui};

use super::layout::Blit;
use super::skin::{Sheet, Skin};

/// Converts skin pixels to the screen, always to whole screen pixels
#[derive(Clone, Copy)]
pub struct Canvas {
    pub origin: Pos2,
    pub unit: f32,
}

impl Canvas {
    pub fn rect(&self, x: u32, y: u32, width: u32, height: u32) -> Rect {
        Rect::from_min_size(self.point(x, y), vec2(width as f32, height as f32) * self.unit)
    }

    pub fn point(&self, x: u32, y: u32) -> Pos2 {
        self.origin + vec2(x as f32, y as f32) * self.unit
    }

    /// The same canvas, starting at another point
    pub fn at(&self, x: u32, y: u32) -> Self {
        Self { origin: self.point(x, y), ..*self }
    }

    /// The same canvas, starting lower
    pub fn below(&self, y: u32) -> Self {
        self.at(0, y)
    }
}

/// Images of a skin in the memory of the graphics card
#[derive(Default)]
pub struct Sprites(HashMap<Sheet, egui::TextureHandle>);

impl Sprites {
    pub fn load(ctx: &egui::Context, skin: &Skin) -> Self {
        Self(Sheet::ALL.iter().filter_map(|sheet| {
            let image = skin.sheet(*sheet)?;
            let size = [image.width() as usize, image.height() as usize];
            let pixels = egui::ColorImage::from_rgba_unmultiplied(size, image.as_raw());
            Some((*sheet, ctx.load_texture(format!("{sheet:?}"), pixels, egui::TextureOptions::NEAREST)))
        }).collect())
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn paint(&self, ui: &Ui, canvas: Canvas, blits: impl IntoIterator<Item = Blit>) {
        for blit in blits {
            let Some(texture) = self.0.get(&blit.sheet) else { continue };
            let [sheet_width, sheet_height] = texture.resolution().map(|side| side as u32);
            // Some skins have smaller images than Winamp's
            let width = blit.size.0.min(sheet_width.saturating_sub(blit.src.0));
            let height = blit.size.1.min(sheet_height.saturating_sub(blit.src.1));
            if width == 0 || height == 0 { continue; }
            let uv = |x: u32, y: u32| pos2(x as f32 / sheet_width as f32, y as f32 / sheet_height as f32);
            ui.painter().image(
                texture.id(),
                canvas.rect(blit.dst.0, blit.dst.1, width, height),
                Rect::from_min_max(uv(blit.src.0, blit.src.1), uv(blit.src.0 + width, blit.src.1 + height)),
                Color32::WHITE,
            );
        }
    }
}
