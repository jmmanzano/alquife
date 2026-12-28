//! What to draw for each Winamp panel, as pieces of the skin images.
//!
//! Independent of the graphics library: the interface paints the pieces as textures and the
//! tests compose them into an image. Sprite coordinates from Webamp (MIT, Jordan Eldredge).

use super::skin::{Sheet, LETTERS_ROW};

pub const PANEL_WIDTH: u32 = 275;
pub const PANEL_HEIGHT: u32 = 116;

/// A piece of a skin image and where it goes, in skin pixels
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Blit {
    pub sheet: Sheet,
    pub src: (u32, u32),
    pub size: (u32, u32),
    pub dst: (u32, u32),
}

const fn blit(sheet: Sheet, src: (u32, u32), size: (u32, u32), dst: (u32, u32)) -> Blit {
    Blit { sheet, src, size, dst }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Playing { Stopped, Playing, Paused }

#[derive(Debug, Clone)]
pub struct MainPanel<'a> {
    pub focused: bool,
    pub playing: Playing,
    pub seconds: u32,
    /// Text already scrolled by the caller
    pub title: &'a str,
    pub kbps: Option<u32>,
    pub khz: Option<u32>,
    pub channels: u16,
    /// 0.0 to 1.0
    pub volume: f32,
    /// -1.0 to 1.0
    pub balance: f32,
    /// 0.0 to 1.0, None when there is nothing to seek in
    pub position: Option<f32>,
    pub shuffle: bool,
    pub repeat: bool,
    pub equalizer_open: bool,
    pub playlist_open: bool,
}

/// Position of a character in text.bmp, as (row, column)
fn glyph(c: char) -> (u32, u32) {
    let c = match c.to_ascii_lowercase() {
        'á' | 'à' | 'â' | 'ã' | 'Á' | 'À' | 'Â' | 'Ã' => 'a',
        'é' | 'è' | 'ê' | 'ë' | 'É' | 'È' | 'Ê' | 'Ë' => 'e',
        'í' | 'ì' | 'î' | 'ï' | 'Í' | 'Ì' | 'Î' | 'Ï' => 'i',
        'ó' | 'ò' | 'ô' | 'õ' | 'Ó' | 'Ò' | 'Ô' | 'Õ' => 'o',
        'ú' | 'ù' | 'û' | 'ü' | 'Ú' | 'Ù' | 'Û' | 'Ü' => 'u',
        'ñ' | 'Ñ' => 'n',
        'ç' | 'Ç' => 'c',
        '’' | '‘' | '`' | '´' => '\'',
        '“' | '”' => '"',
        '–' | '—' => '-',
        '{' | '<' => '[',
        '}' | '>' => ']',
        c => c,
    };
    const SYMBOLS: &str = "0123456789….:()-'!_+\\/[]^&%,=$#";
    match c {
        'a'..='z' => (0, c as u32 - 'a' as u32),
        '"' => (0, 26),
        '@' => (0, 27),
        'å' | 'Å' => (2, 0),
        'ö' | 'Ö' => (2, 1),
        'ä' | 'Ä' => (2, 2),
        '?' => (2, 3),
        '*' => (2, 4),
        c => SYMBOLS.chars().position(|s| s == c).map_or((0, 30), |column| (1, column as u32)),
    }
}

/// Text with the skin font, cut to `width` pixels
pub fn text(content: &str, dst: (u32, u32), width: u32) -> impl Iterator<Item = Blit> + '_ {
    content.chars().zip((0..width).step_by(5)).map(move |(c, x)| {
        let (row, column) = glyph(c);
        blit(Sheet::Text, (column * 5, row * 6), (5.min(width - x), 6), (dst.0 + x, dst.1))
    })
}

/// Title bar buttons are part of the bar; the skin only has separate pieces for the pressed ones
pub fn main_panel(state: &MainPanel) -> Vec<Blit> {
    use Sheet::*;
    let on = |active: bool| if active { 1 } else { 0 };
    let mut out = vec![
        blit(Main, (0, 0), (275, 116), (0, 0)),
        blit(TitleBar, (27, if state.focused { 0 } else { 15 }), (275, 14), (0, 0)),
        blit(TitleBar, (304, 0), (8, 43), (10, 22)),
    ];

    let indicator = match state.playing { Playing::Playing => 0, Playing::Paused => 9, Playing::Stopped => 18 };
    out.push(blit(PlayPause, (indicator, 0), (9, 9), (26, 28)));
    if state.playing == Playing::Playing {
        out.push(blit(PlayPause, (36, 0), (3, 9), (24, 28)));
    }
    if state.playing != Playing::Stopped {
        // Beyond 99 minutes only the last two digits fit
        let (minutes, seconds) = (state.seconds / 60 % 100, state.seconds % 60);
        for (digit, x) in [(minutes / 10, 48), (minutes % 10, 60), (seconds / 10, 78), (seconds % 10, 90)] {
            out.push(blit(Numbers, (digit * 9, 0), (9, 13), (x, 26)));
        }
    }

    out.extend(text(state.title, (111, 27), 154));
    if let Some(kbps) = state.kbps {
        out.extend(text(&format!("{:>3}", kbps.min(999)), (111, 43), 15).collect::<Vec<_>>());
    }
    if let Some(khz) = state.khz {
        out.extend(text(&format!("{:>2}", khz.min(99)), (156, 43), 10).collect::<Vec<_>>());
    }
    out.push(blit(MonoStereo, (29, 12 - 12 * on(state.channels == 1)), (27, 12), (212, 41)));
    out.push(blit(MonoStereo, (0, 12 - 12 * on(state.channels >= 2)), (29, 12), (239, 41)));

    let volume = state.volume.clamp(0.0, 1.0);
    let balance = state.balance.clamp(-1.0, 1.0);
    let level = |amount: f32| ((amount * 28.0).round() as u32).saturating_sub(1) * 15;
    out.push(blit(Volume, (0, level(volume)), (68, 13), (107, 57)));
    out.push(blit(Volume, (15, 422), (14, 11), (107 + (volume * 51.0).round() as u32, 58)));
    out.push(blit(Balance, (9, level(balance.abs())), (38, 13), (177, 57)));
    out.push(blit(Balance, (15, 422), (14, 11), (177 + ((balance + 1.0) * 12.0).round() as u32, 58)));

    out.push(blit(ShufRep, (0, 61 + 12 * on(state.equalizer_open)), (23, 12), (219, 58)));
    out.push(blit(ShufRep, (23, 61 + 12 * on(state.playlist_open)), (23, 12), (242, 58)));

    out.push(blit(PosBar, (0, 0), (248, 10), (16, 72)));
    if let Some(position) = state.position {
        let x = (position.clamp(0.0, 1.0) * 219.0).round() as u32;
        out.push(blit(PosBar, (248, 0), (29, 10), (16 + x, 72)));
    }

    for (i, width) in [23, 23, 23, 23, 22].into_iter().enumerate() {
        out.push(blit(CButtons, (i as u32 * 23, 0), (width, 18), (16 + i as u32 * 23, 88)));
    }
    out.push(blit(CButtons, (114, 0), (22, 16), (136, 89)));
    out.push(blit(ShufRep, (28, 30 * on(state.shuffle)), (47, 15), (164, 89)));
    out.push(blit(ShufRep, (0, 30 * on(state.repeat)), (28, 15), (210, 89)));
    out
}

#[derive(Debug, Clone)]
pub struct EqualizerPanel {
    pub focused: bool,
    pub enabled: bool,
    pub auto: bool,
    /// Preamp and the ten bands, from 0.0 (bottom) to 1.0 (top)
    pub sliders: [f32; 11],
}

pub const EQ_SLIDER_X: [u32; 11] = [21, 78, 96, 114, 132, 150, 168, 186, 204, 222, 240];

/// The curve is not included: it is made of lines, not of pieces of the skin
pub fn equalizer_panel(state: &EqualizerPanel) -> Vec<Blit> {
    use Sheet::EqMain;
    let mut out = vec![
        blit(EqMain, (0, 0), (275, 116), (0, 0)),
        blit(EqMain, (0, if state.focused { 134 } else { 149 }), (275, 14), (0, 0)),
        blit(EqMain, (if state.enabled { 69 } else { 10 }, 119), (26, 12), (14, 18)),
        blit(EqMain, (if state.auto { 95 } else { 36 }, 119), (32, 12), (40, 18)),
        blit(EqMain, (224, 164), (44, 12), (217, 18)),
        blit(EqMain, (0, 294), (113, 19), (86, 17)),
    ];
    for (x, value) in EQ_SLIDER_X.into_iter().zip(state.sliders) {
        let value = value.clamp(0.0, 1.0);
        let frame = (value * 27.0).round() as u32;
        out.push(blit(EqMain, (13 + frame % 14 * 15, 164 + frame / 14 * 65), (14, 63), (x, 38)));
        out.push(blit(EqMain, (0, 164), (11, 11), (x + 1, 38 + ((1.0 - value) * 51.0).round() as u32)));
    }
    out
}

/// Frame of the playlist. The list itself, 20 pixels below the top, is drawn by the caller.
pub fn playlist_frame(focused: bool, height: u32) -> Vec<Blit> {
    use Sheet::PlEdit;
    let height = height.max(PANEL_HEIGHT);
    let row = if focused { 0 } else { 21 };
    let mut out = Vec::new();
    for (x, width) in [(25, 12), (37, 25), (62, 25), (187, 25), (212, 25), (237, 13)] {
        out.push(blit(PlEdit, (127, row), (width, 20), (x, 0)));
    }
    out.push(blit(PlEdit, (0, row), (25, 20), (0, 0)));
    out.push(blit(PlEdit, (26, row), (100, 20), (87, 0)));
    out.push(blit(PlEdit, (153, row), (25, 20), (250, 0)));
    let bottom = height - 38;
    let mut y = 20;
    while y < bottom {
        let part = (bottom - y).min(29);
        out.push(blit(PlEdit, (0, 42), (12, part), (0, y)));
        out.push(blit(PlEdit, (31, 42), (20, part), (255, y)));
        y += part;
    }
    out.push(blit(PlEdit, (0, 72), (125, 38), (0, bottom)));
    out.push(blit(PlEdit, (126, 72), (150, 38), (125, bottom)));
    out
}

/// Width of a title written with the letters of the skin
fn title_width(title: &str, letters: &[(u32, u32)]) -> u32 {
    title.chars().map(|c| letter(c, letters).map_or(5, |(_, width)| width)).sum()
}

fn letter(c: char, letters: &[(u32, u32)]) -> Option<(u32, u32)> {
    let index = (c.to_ascii_uppercase() as u32).checked_sub('A' as u32)?;
    letters.get(index as usize).copied()
}

/// Frame of a window of any size, with its title. The close button is part of it.
pub fn window_frame(focused: bool, (width, height): (u32, u32), title: &str, letters: &[(u32, u32)]) -> Vec<Blit> {
    use Sheet::Gen;
    let (width, height) = (width.max(PANEL_WIDTH), height.max(PANEL_HEIGHT));
    let row = if focused { 0 } else { 21 };
    let mut out = Vec::new();
    // Repeats a piece from `from` to `to`, cutting the last one
    let across = |out: &mut Vec<Blit>, src: (u32, u32), size: (u32, u32), from: u32, to: u32, y: u32| {
        let mut x = from;
        while x < to {
            let part = size.0.min(to - x);
            out.push(blit(Gen, src, (part, size.1), (x, y)));
            x += part;
        }
    };

    let text = title_width(title, letters);
    let middle = (text + 8).min(width - 100);
    let left = (width - middle) / 2;
    across(&mut out, (104, row), (25, 20), 25, left - 25, 0);
    across(&mut out, (52, row), (25, 20), left, left + middle, 0);
    across(&mut out, (104, row), (25, 20), left + middle + 25, width - 25, 0);
    for (src, x) in [(0, 0), (26, left - 25), (78, left + middle), (130, width - 25)] {
        out.push(blit(Gen, (src, row), (25, 20), (x, 0)));
    }
    if text + 8 <= middle {
        let mut x = left + 4;
        for c in title.chars() {
            let Some((src, letter_width)) = letter(c, letters) else { x += 5; continue };
            out.push(blit(Gen, (src, LETTERS_ROW + if focused { 0 } else { 8 }), (letter_width, 7), (x, 4)));
            x += letter_width;
        }
    }

    let bottom = height - 14;
    let mut y = 20;
    while y < bottom - 24 {
        let part = (bottom - 24 - y).min(29);
        out.push(blit(Gen, (127, 42), (11, part), (0, y)));
        out.push(blit(Gen, (139, 42), (8, part), (width - 8, y)));
        y += part;
    }
    out.push(blit(Gen, (158, 42), (11, 24), (0, bottom - 24)));
    out.push(blit(Gen, (170, 42), (8, 24), (width - 8, bottom - 24)));
    across(&mut out, (127, 72), (25, 14), 125, width - 125, bottom);
    out.push(blit(Gen, (0, 42), (125, 14), (0, bottom)));
    out.push(blit(Gen, (0, 57), (125, 14), (width - 125, bottom)));
    out
}

/// Button of any width, without its text
pub fn window_button(pressed: bool, (x, y): (u32, u32), width: u32) -> Vec<Blit> {
    let row = if pressed { 15 } else { 0 };
    let mut out = vec![blit(Sheet::GenEx, (0, row), (4, 15), (x, y))];
    let mut at = 4;
    while at + 4 < width {
        let part = (width - 4 - at).min(39);
        out.push(blit(Sheet::GenEx, (4, row), (part, 15), (x + at, y)));
        at += part;
    }
    out.push(blit(Sheet::GenEx, (43, row), (4, 15), (x + width - 4, y)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::skin::Skin;
    use image::{Rgba, RgbaImage};

    fn playing() -> MainPanel<'static> {
        // Same state as the reference screenshot
        MainPanel {
            focused: true, playing: Playing::Playing, seconds: 3,
            title: "1. DJ Mike Llama - Llama Whipping Intro", kbps: Some(128), khz: Some(44), channels: 2,
            volume: 0.75, balance: 0.0, position: Some(0.6), shuffle: true, repeat: true,
            equalizer_open: true, playlist_open: true,
        }
    }

    fn equalizer() -> EqualizerPanel {
        EqualizerPanel { focused: false, enabled: true, auto: true, sliders: [0.5; 11] }
    }

    fn all_states() -> Vec<Blit> {
        let mut out = Vec::new();
        for step in 0..=100 {
            let v = step as f32 / 100.0;
            let state = MainPanel { volume: v, balance: v * 2.0 - 1.0, position: Some(v), channels: step % 3, seconds: step as u32 * 97, ..playing() };
            out.extend(main_panel(&state));
            out.extend(equalizer_panel(&EqualizerPanel { sliders: [v; 11], ..equalizer() }));
        }
        out
    }

    #[test]
    fn pieces_never_leave_the_panel() {
        for b in all_states() {
            assert!(b.dst.0 + b.size.0 <= PANEL_WIDTH && b.dst.1 + b.size.1 <= PANEL_HEIGHT, "{b:?}");
        }
        let letters: Vec<_> = (0..26).map(|i| (1 + i * 7, 6)).collect();
        for size in [(0, 0), (275, 116), (276, 117), (301, 145), (900, 700)] {
            for title in ["", "Alquife Library", "A title that is much longer than the smallest window allowed for it"] {
                for b in window_frame(true, size, title, &letters) {
                    assert!(b.dst.0 + b.size.0 <= size.0.max(PANEL_WIDTH) && b.dst.1 + b.size.1 <= size.1.max(PANEL_HEIGHT), "{b:?}");
                }
            }
        }
        for width in [8, 47, 48, 200] {
            assert_eq!(window_button(false, (0, 0), width).iter().map(|b| b.size.0).sum::<u32>(), width);
        }
        for height in [0, 116, 117, 145, 400] {
            for b in playlist_frame(true, height) {
                assert!(b.dst.0 + b.size.0 <= PANEL_WIDTH && b.dst.1 + b.size.1 <= height.max(PANEL_HEIGHT), "{b:?}");
            }
        }
    }

    #[test]
    fn accents_fall_back_to_plain_letters() {
        for (accented, plain) in "ñÁéÍóÚüç".chars().zip("naeiouuc".chars()) {
            assert_eq!(glyph(accented), glyph(plain), "{accented}");
        }
        assert_eq!(glyph('日'), glyph(' '));
    }

    fn paint(canvas: &mut RgbaImage, skin: &Skin, blits: &[Blit], top: u32) {
        for b in blits {
            let Some(sheet) = skin.sheet(b.sheet) else { continue };
            for (y, x) in (0..b.size.1).flat_map(|y| (0..b.size.0).map(move |x| (y, x))) {
                if let Some(pixel) = sheet.get_pixel_checked(b.src.0 + x, b.src.1 + y) {
                    canvas.put_pixel(b.dst.0 + x, top + b.dst.1 + y, *pixel);
                }
            }
        }
    }

    /// Fixed areas must be identical to the screenshot of the real skin.
    /// WSZ_SKIN=skin.wsz WSZ_SHOT=shot.png [WSZ_OUT=out.png] cargo test -- --ignored
    #[test]
    #[ignore = "needs a real skin file and its screenshot"]
    fn matches_the_reference_screenshot() {
        let skin = Skin::from_wsz(&std::fs::read(std::env::var("WSZ_SKIN").unwrap()).unwrap(), None).unwrap();
        let shot = image::open(std::env::var("WSZ_SHOT").unwrap()).unwrap().into_rgba8();
        let mut canvas = RgbaImage::from_pixel(275, 348, Rgba([0, 0, 0, 255]));
        paint(&mut canvas, &skin, &main_panel(&playing()), 0);
        paint(&mut canvas, &skin, &equalizer_panel(&equalizer()), 116);
        paint(&mut canvas, &skin, &playlist_frame(false, 116), 232);
        if let Ok(path) = std::env::var("WSZ_OUT") { canvas.save(path).unwrap(); }

        // x, y, width, height of what moves or depends on the song
        let mut moving = vec![
            (24, 43, 76, 16),   // analyzer
            (107, 57, 108, 13), // volume and balance
            (16, 72, 248, 10),  // position
            (86, 133, 113, 19), // curve
            (12, 252, 243, 58), // songs
            (255, 252, 20, 58), // scroll bar
            (125, 310, 150, 38), // playlist times
        ];
        moving.extend(EQ_SLIDER_X.map(|x| (x, 116 + 38, 14, 63)));
        let wrong: Vec<_> = canvas.enumerate_pixels()
            .filter(|(x, y, _)| !moving.iter().any(|(l, t, w, h)| (*l..l + w).contains(x) && (*t..t + h).contains(y)))
            .filter(|(x, y, pixel)| *pixel != shot.get_pixel(*x, *y))
            .map(|(x, y, _)| (x, y)).collect();
        let bounds = |f: fn(&(u32, u32)) -> u32| (wrong.iter().map(f).min(), wrong.iter().map(f).max());
        assert!(wrong.is_empty(), "{} different pixels, x {:?} y {:?}: {:?}", wrong.len(), bounds(|p| p.0), bounds(|p| p.1), &wrong[..wrong.len().min(40)]);
    }
}
