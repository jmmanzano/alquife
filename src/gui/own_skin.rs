//! The skin of Alquife, drawn here from scratch with the colors of its icon.
//!
//! It only has the pieces of the look of the library; the classic panels need another skin.

use std::collections::HashMap;

use image::{Rgba, RgbaImage};

use super::skin::{PlaylistStyle, Rgb, Sheet, Skin, VisColors, WindowStyle};

const WINDOW: Rgb = [28, 33, 41];
const SUNKEN: Rgb = [17, 20, 25];
const EDGE: Rgb = [70, 77, 90];
const TITLE: Rgb = [40, 46, 57];
const BUTTON: Rgb = [49, 56, 69];
const BUTTON_LIGHT: Rgb = [66, 74, 89];
const TEXT: Rgb = [214, 219, 227];
const FAINT: Rgb = [122, 130, 145];
const COPPER: Rgb = [205, 116, 58];
const COPPER_LIGHT: Rgb = [240, 160, 98];
const COPPER_DARK: Rgb = [122, 64, 30];
const GREEN: Rgb = [92, 203, 121];

struct Drawing(RgbaImage);

impl Drawing {
    /// Transparent at first
    fn new(width: u32, height: u32) -> Self {
        Self(RgbaImage::new(width, height))
    }

    fn fill(&mut self, (x, y): (u32, u32), (width, height): (u32, u32), [r, g, b]: Rgb) {
        for (x, y) in (y..y + height).flat_map(|y| (x..x + width).map(move |x| (x, y))) {
            self.0.put_pixel(x, y, Rgba([r, g, b, 255]));
        }
    }

    /// Box with a border and without the pixels of its corners
    fn plate(&mut self, (x, y): (u32, u32), (width, height): (u32, u32), border: Rgb, inside: Rgb) {
        self.fill((x, y), (width, height), WINDOW);
        self.fill((x + 1, y), (width - 2, height), border);
        self.fill((x, y + 1), (width, height - 2), border);
        self.fill((x + 1, y + 1), (width - 2, height - 2), inside);
    }

    /// Triangle 7 pixels wide that points up or down
    fn arrow(&mut self, (x, y): (u32, u32), up: bool, color: Rgb) {
        for i in 0..4 {
            self.fill((x + 3 - i, if up { y + i } else { y + 3 - i }), (1 + 2 * i, 1), color);
        }
    }

    fn cross(&mut self, (x, y): (u32, u32), color: Rgb) {
        for i in 0..5 {
            self.fill((x + 2 + i, y + 2 + i), (1, 1), color);
            self.fill((x + 6 - i, y + 2 + i), (1, 1), color);
        }
    }
}

/// Frame of the windows, in the places where gen.bmp has each piece
fn frame() -> RgbaImage {
    let mut d = Drawing::new(194, 109);
    for (row, focused) in [(0, true), (21, false)] {
        let (title, line) = if focused { (TITLE, COPPER) } else { (WINDOW, EDGE) };
        for x in [0, 26, 52, 78, 104, 130] {
            d.fill((x, row), (25, 20), WINDOW);
            d.fill((x, row), (25, 14), title);
            d.fill((x, row), (25, 1), EDGE);
            d.fill((x, row + 14), (25, 1), line);
        }
        d.fill((0, row), (1, 20), EDGE);
        d.fill((154, row), (1, 20), EDGE);
        d.cross((144, row + 3), if focused { TEXT } else { FAINT });
        // Sound bars on both sides of the title, like those of the icon
        for (i, height) in [1, 2, 4, 3, 6, 8].into_iter().enumerate() {
            let color = if focused { COPPER } else { EDGE };
            for x in [26 + 2 + i as u32 * 4, 78 + 20 - i as u32 * 4] {
                d.fill((x, row + 11 - height), (3, height), color);
            }
        }
    }
    // Sides, the end of both sides, and the bottom
    for (x, y, width, height, edge) in [(127, 42, 11, 29, 127), (139, 42, 8, 29, 146), (158, 42, 11, 24, 158), (170, 42, 8, 24, 177)] {
        d.fill((x, y), (width, height), WINDOW);
        d.fill((edge, y), (1, height), EDGE);
    }
    for (x, y, width) in [(127, 72, 25), (0, 42, 125), (0, 57, 125)] {
        d.fill((x, y), (width, 14), WINDOW);
        d.fill((x, y + 13), (width, 1), EDGE);
    }
    d.fill((0, 42), (1, 14), EDGE);
    d.fill((124, 57), (1, 14), EDGE);
    // Corner to change the size
    for i in 0..3 {
        for step in 0..=i { d.fill((113 + i * 3, 57 + 9 - step * 3), (2, 2), COPPER); }
    }
    // Close button while it is held
    d.fill((148, 42), (9, 9), COPPER);
    d.cross((148, 42), SUNKEN);
    d.0
}

/// Buttons and bars, in the places where genex.bmp has each piece
fn buttons() -> RgbaImage {
    let mut d = Drawing::new(112, 59);
    d.plate((0, 0), (47, 15), EDGE, BUTTON);
    d.fill((1, 1), (45, 1), BUTTON_LIGHT);
    d.plate((0, 15), (47, 15), COPPER, WINDOW);
    for (x, border, inside, arrow) in [(0, EDGE, BUTTON, TEXT), (28, COPPER, WINDOW, COPPER_LIGHT)] {
        d.plate((x, 31), (14, 14), border, inside);
        d.arrow((x + 3, 36), true, arrow);
        d.plate((x + 14, 31), (14, 14), border, inside);
        d.arrow((x + 17, 36), false, arrow);
    }
    for (at, border, inside) in [(0, COPPER_LIGHT, COPPER), (1, TEXT, COPPER_LIGHT)] {
        let (vertical, horizontal) = ((56 + at * 14, 31), (84, 31 + at * 14));
        d.plate(vertical, (14, 28), border, inside);
        d.plate(horizontal, (28, 14), border, inside);
        for i in 0..3 {
            d.fill((vertical.0 + 4, vertical.1 + 11 + i * 2), (6, 1), COPPER_DARK);
            d.fill((horizontal.0 + 11 + i * 2, horizontal.1 + 4), (1, 6), COPPER_DARK);
        }
    }
    // Where skins say the color of the text of the buttons, for those that borrow them
    d.fill((54, 0), (1, 1), TEXT);
    d.0
}

/// Minimize button, in the place where titlebar.bmp has it
fn title_buttons() -> RgbaImage {
    let mut d = Drawing::new(18, 18);
    d.fill((11, 6), (5, 1), TEXT);
    d.fill((9, 9), (9, 9), COPPER);
    d.fill((11, 15), (5, 1), SUNKEN);
    d.0
}

fn analyzer_colors() -> VisColors {
    let mix = |a: Rgb, b: Rgb, part: usize| std::array::from_fn(|i| ((a[i] as usize * (15 - part) + b[i] as usize * part) / 15) as u8);
    std::array::from_fn(|i| match i {
        0 => SUNKEN,
        1 => TITLE,
        2..=17 => mix(COPPER, GREEN, i - 2),
        18..=22 => TEXT,
        _ => FAINT,
    })
}

pub fn skin() -> Skin {
    Skin {
        sheets: HashMap::from([(Sheet::Gen, frame()), (Sheet::GenEx, buttons()), (Sheet::TitleBar, title_buttons())]),
        playlist: PlaylistStyle { normal: GREEN, current: COPPER_LIGHT, normal_bg: SUNKEN, selected_bg: COPPER_DARK, font: None },
        window: WindowStyle {
            item_bg: SUNKEN, item_text: GREEN, window_bg: WINDOW, button_text: TEXT, window_text: TEXT, divider: EDGE,
            selected_bg: COPPER_DARK, selected_text: [255; 3], header_bg: TITLE, header_text: COPPER_LIGHT, scroll_bg: SUNKEN,
        },
        letters: Vec::new(),
        vis_colors: analyzer_colors(),
        classic: false,
        damaged: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::layout::{window_button, window_frame, Blit};

    #[test]
    fn every_piece_of_a_window_is_drawn() {
        let skin = skin();
        let mut pieces = vec![];
        for on in [true, false] {
            pieces.extend(window_frame(on, (400, 300), "Alquife", &skin.letters));
            pieces.extend(window_button(on, (0, 0), 60));
        }
        let handles = [((0, 31), (56, 14)), ((56, 31), (28, 28)), ((84, 31), (28, 28))];
        pieces.extend(handles.map(|(src, size)| Blit { sheet: Sheet::GenEx, src, size, dst: (0, 0) }));
        pieces.push(Blit { sheet: Sheet::Gen, src: (148, 42), size: (9, 9), dst: (0, 0) });
        for piece in pieces {
            let sheet = skin.sheet(piece.sheet).unwrap();
            for (x, y) in (0..piece.size.1).flat_map(|y| (0..piece.size.0).map(move |x| (x, y))) {
                assert_eq!(sheet.get_pixel(piece.src.0 + x, piece.src.1 + y)[3], 255, "{piece:?} {x} {y}");
            }
        }
    }
}
