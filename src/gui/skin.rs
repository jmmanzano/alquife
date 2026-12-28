//! Classic Winamp 2 skins (.wsz): a ZIP with BMP sprite sheets and text settings.

use std::collections::HashMap;
use std::io::{Cursor, Read};

use image::{ImageFormat, ImageReader, RgbaImage};

/// Largest skin file accepted
const MAX_ARCHIVE_BYTES: usize = 32 * 1024 * 1024;
/// Largest uncompressed file accepted inside a skin
const MAX_ENTRY_BYTES: u64 = 8 * 1024 * 1024;
const MAX_ENTRIES: usize = 1024;
const MAX_SHEET_SIDE: u32 = 2048;
/// Letters of the active window titles in gen.bmp; those of the inactive ones are 8 pixels below
pub const LETTERS_ROW: u32 = 88;

#[derive(Debug, thiserror::Error)]
pub enum SkinError {
    #[error("The skin file is too large")]
    TooLarge,
    #[error("Not a valid .wsz file: {0}")]
    Archive(#[from] zip::result::ZipError),
    #[error("The file has no skin images")]
    Empty,
}

/// Sprite sheets drawn by the interface
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Sheet {
    Main,
    TitleBar,
    CButtons,
    Numbers,
    /// Optional variant of the digits, with its own minus sign
    NumsEx,
    Text,
    PlayPause,
    MonoStereo,
    PosBar,
    Volume,
    Balance,
    ShufRep,
    EqMain,
    /// Optional, only used by the collapsed equalizer
    EqEx,
    PlEdit,
    /// Frame of the other windows, such as the library
    Gen,
    /// Buttons, scroll bars and colors of the other windows
    GenEx,
}

impl Sheet {
    pub const ALL: [Sheet; 17] = [
        Sheet::Main,
        Sheet::TitleBar,
        Sheet::CButtons,
        Sheet::Numbers,
        Sheet::NumsEx,
        Sheet::Text,
        Sheet::PlayPause,
        Sheet::MonoStereo,
        Sheet::PosBar,
        Sheet::Volume,
        Sheet::Balance,
        Sheet::ShufRep,
        Sheet::EqMain,
        Sheet::EqEx,
        Sheet::PlEdit,
        Sheet::Gen,
        Sheet::GenEx,
    ];

    fn file_name(self) -> &'static str {
        match self {
            Sheet::Main => "main.bmp",
            Sheet::TitleBar => "titlebar.bmp",
            Sheet::CButtons => "cbuttons.bmp",
            Sheet::Numbers => "numbers.bmp",
            Sheet::NumsEx => "nums_ex.bmp",
            Sheet::Text => "text.bmp",
            Sheet::PlayPause => "playpaus.bmp",
            Sheet::MonoStereo => "monoster.bmp",
            Sheet::PosBar => "posbar.bmp",
            Sheet::Volume => "volume.bmp",
            Sheet::Balance => "balance.bmp",
            Sheet::ShufRep => "shufrep.bmp",
            Sheet::EqMain => "eqmain.bmp",
            Sheet::EqEx => "eq_ex.bmp",
            Sheet::PlEdit => "pledit.bmp",
            Sheet::Gen => "gen.bmp",
            Sheet::GenEx => "genex.bmp",
        }
    }

    fn is_optional(self) -> bool {
        matches!(self, Sheet::NumsEx | Sheet::EqEx)
    }

    /// Early skins do not have it, and the classic panels do not need it
    fn is_dispensable(self) -> bool {
        matches!(self, Sheet::Gen | Sheet::GenEx)
    }
}

pub type Rgb = [u8; 3];

/// Colors and font of the playlist (pledit.txt)
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaylistStyle {
    pub normal: Rgb,
    pub current: Rgb,
    pub normal_bg: Rgb,
    pub selected_bg: Rgb,
    pub font: Option<String>,
}

impl Default for PlaylistStyle {
    fn default() -> Self {
        Self {
            normal: [0, 255, 0],
            current: [255, 255, 255],
            normal_bg: [0, 0, 0],
            selected_bg: [0, 0, 198],
            font: None,
        }
    }
}

/// Colors of the windows other than the player (first row of genex.bmp)
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowStyle {
    pub item_bg: Rgb,
    pub item_text: Rgb,
    pub window_bg: Rgb,
    pub button_text: Rgb,
    pub window_text: Rgb,
    pub divider: Rgb,
    pub selected_bg: Rgb,
    pub selected_text: Rgb,
    pub header_bg: Rgb,
    pub header_text: Rgb,
    pub scroll_bg: Rgb,
}

impl WindowStyle {
    fn new(colors: Option<&RgbaImage>, frame: Option<&RgbaImage>, own_colors: bool, playlist: &PlaylistStyle) -> Self {
        let pixel = |image: Option<&RgbaImage>, x, y| image.and_then(|image| image.get_pixel_checked(x, y)).map(|p| [p[0], p[1], p[2]]);
        // Colors that a skin does not define have the background of the image
        let unused = pixel(colors, 47, 0);
        let color = |x| pixel(colors, x, 0).filter(|color| Some(*color) != unused);
        let button_text = color(54).unwrap_or([0, 0, 0]);
        if own_colors {
            let item_text = color(50).unwrap_or(playlist.normal);
            let window_bg = color(52).unwrap_or([56, 55, 87]);
            let window_text = color(56).unwrap_or_else(|| readable_on(window_bg));
            let selected_bg = color(86).or(color(60)).unwrap_or(playlist.selected_bg);
            return Self {
                item_bg: color(48).unwrap_or(playlist.normal_bg),
                item_text, window_bg, button_text, window_text,
                divider: color(58).unwrap_or(window_text),
                selected_bg,
                selected_text: color(84).unwrap_or(item_text),
                header_bg: color(62).unwrap_or(window_bg),
                header_text: color(64).unwrap_or(window_text),
                scroll_bg: color(82).unwrap_or(window_bg),
            };
        }
        // The colors of another skin would not match: use those of the playlist and the frame
        let window_bg = pixel(frame, 139, 77).unwrap_or([56, 55, 87]);
        let window_text = readable_on(window_bg);
        let mix = |a: Rgb, b: Rgb| std::array::from_fn(|i| ((a[i] as u16 * 2 + b[i] as u16) / 3) as u8);
        Self {
            item_bg: playlist.normal_bg, item_text: playlist.normal, window_bg, button_text, window_text,
            divider: mix(window_bg, window_text), selected_bg: playlist.selected_bg, selected_text: playlist.current,
            header_bg: window_bg, header_text: window_text, scroll_bg: playlist.normal_bg,
        }
    }
}

fn readable_on([r, g, b]: Rgb) -> Rgb {
    let light = r as u32 * 299 + g as u32 * 587 + b as u32 * 114 > 128_000;
    if light { [0; 3] } else { [255; 3] }
}

/// Analyzer colors: background, dots, 16 bar levels from the top, 5 for the wave, peaks
pub type VisColors = [Rgb; 24];

const DEFAULT_VIS_COLORS: VisColors = [
    [0, 0, 0], [24, 33, 41], [239, 49, 16], [206, 41, 16], [214, 90, 0], [214, 102, 0],
    [214, 115, 0], [198, 123, 8], [222, 165, 24], [214, 181, 33], [189, 222, 41], [148, 222, 33],
    [41, 206, 16], [50, 190, 16], [57, 181, 16], [49, 156, 8], [41, 148, 0], [24, 132, 8],
    [255, 255, 255], [214, 214, 222], [181, 189, 189], [160, 170, 175], [148, 156, 165],
    [150, 150, 150],
];

#[derive(Debug, Clone)]
pub struct Skin {
    pub(super) sheets: HashMap<Sheet, RgbaImage>,
    pub playlist: PlaylistStyle,
    pub window: WindowStyle,
    /// Position and width of the letters A to Z of the window titles; empty if there are none
    pub letters: Vec<(u32, u32)>,
    pub vis_colors: VisColors,
    /// Whether it has all the images of the classic panels
    pub classic: bool,
    /// Files that were present but could not be read, to warn the user
    pub damaged: Vec<String>,
}

impl Skin {
    /// Read a skin. Whatever it lacks is taken from `base`.
    pub fn from_wsz(bytes: &[u8], base: Option<&Skin>) -> Result<Self, SkinError> {
        if bytes.len() > MAX_ARCHIVE_BYTES {
            return Err(SkinError::TooLarge);
        }
        let mut files = Files::read(bytes)?;
        let mut sheets = HashMap::new();
        for sheet in Sheet::ALL {
            if let Some(data) = files.contents.get(sheet.file_name()) {
                match decode_bmp(data) {
                    Some(image) => { sheets.insert(sheet, image); }
                    None => files.damaged.push(sheet.file_name().to_string()),
                }
            }
        }
        // Early skins have no balance image: Winamp draws it with the volume one
        if !sheets.contains_key(&Sheet::Balance) {
            if let Some(volume) = sheets.get(&Sheet::Volume).cloned() {
                sheets.insert(Sheet::Balance, volume);
            }
        }
        if sheets.is_empty() && files.damaged.is_empty() {
            return Err(SkinError::Empty);
        }
        let own_colors = sheets.contains_key(&Sheet::GenEx);
        let mut classic = true;
        for sheet in Sheet::ALL {
            if sheets.contains_key(&sheet) || sheet.is_optional() {
                continue;
            }
            // A base without classic panels only has a few pieces of their images
            if !sheet.is_dispensable() && !base.is_some_and(|base| base.classic) { classic = false; }
            if let Some(image) = base.and_then(|base| base.sheets.get(&sheet)) {
                sheets.insert(sheet, image.clone());
            }
        }
        let playlist = files.text("pledit.txt").map(|t| parse_pledit(&t)).unwrap_or_default();
        let window = WindowStyle::new(sheets.get(&Sheet::GenEx), sheets.get(&Sheet::Gen), own_colors, &playlist);

        Ok(Self {
            letters: sheets.get(&Sheet::Gen).map(find_letters).unwrap_or_default(),
            sheets,
            playlist,
            window,
            vis_colors: files.text("viscolor.txt").map(|t| parse_viscolor(&t)).unwrap_or(DEFAULT_VIS_COLORS),
            classic,
            damaged: files.damaged,
        })
    }

    pub fn sheet(&self, sheet: Sheet) -> Option<&RgbaImage> {
        self.sheets.get(&sheet)
    }
}

/// Letters of gen.bmp have different widths, separated by a column of the background color
fn find_letters(image: &RgbaImage) -> Vec<(u32, u32)> {
    let mut letters = Vec::new();
    let Some(background) = image.get_pixel_checked(0, LETTERS_ROW) else { return letters };
    let mut x = 1;
    while letters.len() < 26 {
        let width = (x..image.width()).take_while(|x| image.get_pixel(*x, LETTERS_ROW) != background).count() as u32;
        if width == 0 || width > 20 { return Vec::new(); }
        letters.push((x, width));
        x += width + 1;
    }
    letters
}

/// Files of the archive that a skin can use, by lower case name and without folders
struct Files {
    contents: HashMap<String, Vec<u8>>,
    damaged: Vec<String>,
}

impl Files {
    fn read(bytes: &[u8]) -> Result<Self, SkinError> {
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes))?;
        if archive.len() > MAX_ENTRIES {
            return Err(SkinError::TooLarge);
        }
        let mut contents = HashMap::new();
        let mut damaged = Vec::new();
        for index in 0..archive.len() {
            let Ok(entry) = archive.by_index(index) else { continue };
            let Ok(name) = entry.name() else { continue };
            let name = name.rsplit(['/', '\\']).next().unwrap_or_default().to_lowercase();
            let wanted = matches!(name.as_str(), "pledit.txt" | "viscolor.txt")
                || Sheet::ALL.iter().any(|sheet| sheet.file_name() == name);
            if !wanted || contents.contains_key(&name) {
                continue;
            }
            // The size in the header may be false, so the limit is applied while reading
            let mut data = Vec::new();
            match entry.take(MAX_ENTRY_BYTES + 1).read_to_end(&mut data) {
                Ok(_) if data.len() as u64 <= MAX_ENTRY_BYTES => { contents.insert(name, data); }
                _ => damaged.push(name),
            }
        }
        Ok(Self { contents, damaged })
    }

    /// Skins predate UTF-8; everything that matters in these files is ASCII
    fn text(&self, name: &str) -> Option<String> {
        self.contents.get(name).map(|data| String::from_utf8_lossy(data).into_owned())
    }
}

fn decode_bmp(data: &[u8]) -> Option<RgbaImage> {
    let mut reader = ImageReader::with_format(Cursor::new(data), ImageFormat::Bmp);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_SHEET_SIDE);
    limits.max_image_height = Some(MAX_SHEET_SIDE);
    reader.limits(limits);
    let mut image = reader.decode().ok()?.into_rgba8();
    // Some 32-bit files leave the alpha channel at zero; skins have no transparency
    image.pixels_mut().for_each(|pixel| pixel[3] = 255);
    Some(image)
}

fn parse_hex_color(value: &str) -> Option<Rgb> {
    let hex: String = value.trim().trim_start_matches('#').chars().take_while(char::is_ascii_hexdigit).collect();
    if hex.len() != 6 {
        return None;
    }
    let number = u32::from_str_radix(&hex, 16).ok()?;
    Some([(number >> 16) as u8, (number >> 8) as u8, number as u8])
}

fn parse_pledit(text: &str) -> PlaylistStyle {
    let mut style = PlaylistStyle::default();
    for line in text.lines() {
        let Some((key, value)) = line.split_once('=') else { continue };
        let color = parse_hex_color(value);
        match (key.trim().to_lowercase().as_str(), color) {
            ("normal", Some(color)) => style.normal = color,
            ("current", Some(color)) => style.current = color,
            ("normalbg", Some(color)) => style.normal_bg = color,
            ("selectedbg", Some(color)) => style.selected_bg = color,
            ("font", _) if !value.trim().is_empty() => style.font = Some(value.trim().to_string()),
            _ => {}
        }
    }
    style
}

fn parse_viscolor(text: &str) -> VisColors {
    let mut colors = DEFAULT_VIS_COLORS;
    let parsed = text.lines().filter_map(|line| {
        let line = line.split("//").next()?;
        let mut parts = line
            .split(|c: char| !c.is_ascii_digit())
            .filter(|part| !part.is_empty())
            .map(|part| part.parse::<u8>().ok());
        Some([parts.next()??, parts.next()??, parts.next()??])
    });
    for (slot, color) in colors.iter_mut().zip(parsed) {
        *slot = color;
    }
    colors
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    fn bmp(width: u32, height: u32, color: [u8; 3]) -> Vec<u8> {
        let image = image::RgbImage::from_pixel(width, height, image::Rgb(color));
        let mut out = Cursor::new(Vec::new());
        image.write_to(&mut out, ImageFormat::Bmp).unwrap();
        out.into_inner()
    }

    fn wsz(files: &[(&str, Vec<u8>)]) -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, data) in files {
            zip.start_file(*name, SimpleFileOptions::default()).unwrap();
            zip.write_all(data).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    fn base() -> Skin {
        let files: Vec<_> = Sheet::ALL.iter().map(|s| (s.file_name(), bmp(4, 4, [1, 2, 3]))).collect();
        Skin::from_wsz(&wsz(&files), None).unwrap()
    }

    fn color(skin: &Skin, sheet: Sheet) -> [u8; 4] {
        skin.sheet(sheet).unwrap().get_pixel(0, 0).0
    }

    #[test]
    fn missing_images_come_from_the_base_skin() {
        let skin = Skin::from_wsz(&wsz(&[("main.bmp", bmp(4, 4, [9, 9, 9]))]), Some(&base())).unwrap();
        assert_eq!(color(&skin, Sheet::Main), [9, 9, 9, 255]);
        assert_eq!(color(&skin, Sheet::Text), [1, 2, 3, 255]);
        // Optional images are never mixed: they would not match the digits of this skin
        assert!(skin.sheet(Sheet::NumsEx).is_none());
    }

    #[test]
    fn the_classic_panels_need_all_their_images() {
        let files = [("main.bmp", bmp(4, 4, [9, 9, 9]))];
        let own = crate::gui::own_skin::skin();
        assert!(base().classic && Skin::from_wsz(&wsz(&files), Some(&base())).unwrap().classic);
        let skin = Skin::from_wsz(&wsz(&files), Some(&own)).unwrap();
        assert!(!skin.classic && skin.sheet(Sheet::Gen).is_some());
        assert!(matches!(Skin::from_wsz(&wsz(&[("readme.txt", vec![1])]), Some(&own)), Err(SkinError::Empty)));
    }

    #[test]
    fn names_ignore_case_and_folders() {
        let files = [("My Skin/Main.BMP", bmp(4, 4, [9, 9, 9])), ("My Skin\\TEXT.bmp", bmp(4, 4, [8, 8, 8]))];
        let skin = Skin::from_wsz(&wsz(&files), Some(&base())).unwrap();
        assert_eq!(color(&skin, Sheet::Main), [9, 9, 9, 255]);
        assert_eq!(color(&skin, Sheet::Text), [8, 8, 8, 255]);
    }

    #[test]
    fn a_complete_skin_does_not_need_the_library_images() {
        let files: Vec<_> = Sheet::ALL.iter().filter(|s| !s.is_dispensable()).map(|s| (s.file_name(), bmp(4, 4, [1, 2, 3]))).collect();
        let skin = Skin::from_wsz(&wsz(&files), None).unwrap();
        assert!(skin.sheet(Sheet::Gen).is_none() && skin.letters.is_empty());
        assert_eq!(skin.window.item_text, PlaylistStyle::default().normal);
    }

    #[test]
    fn library_colors_come_from_the_skin_or_from_its_playlist() {
        let playlist = PlaylistStyle { normal: [7, 7, 7], ..Default::default() };
        let mut colors = RgbaImage::from_pixel(130, 75, image::Rgba([0, 198, 255, 255]));
        colors.put_pixel(48, 0, image::Rgba([1, 1, 1, 255]));
        colors.put_pixel(60, 0, image::Rgba([2, 2, 2, 255]));
        let own = WindowStyle::new(Some(&colors), None, true, &playlist);
        assert_eq!((own.item_bg, own.item_text, own.selected_bg), ([1; 3], [7; 3], [2; 3]));
        let frame = RgbaImage::from_pixel(194, 109, image::Rgba([240, 240, 240, 255]));
        let borrowed = WindowStyle::new(Some(&colors), Some(&frame), false, &playlist);
        assert_eq!((borrowed.window_bg, borrowed.window_text, borrowed.selected_bg), ([240; 3], [0; 3], playlist.selected_bg));
    }

    #[test]
    fn title_letters_have_their_own_width() {
        let mut image = RgbaImage::from_pixel(200, 109, image::Rgba([9, 9, 9, 255]));
        let mut x = 1;
        for letter in 0..26 {
            for _ in 0..4 + letter % 2 { image.put_pixel(x, LETTERS_ROW, image::Rgba([1, 1, 1, 255])); x += 1; }
            x += 1;
        }
        let letters = find_letters(&image);
        assert_eq!((letters.len(), letters[0], letters[1], letters[2]), (26, (1, 4), (6, 5), (12, 4)));
        assert!(find_letters(&RgbaImage::new(194, 109)).is_empty());
    }

    #[test]
    fn balance_uses_the_volume_image_when_missing() {
        let skin = Skin::from_wsz(&wsz(&[("volume.bmp", bmp(4, 4, [7, 7, 7]))]), Some(&base())).unwrap();
        assert_eq!(color(&skin, Sheet::Balance), [7, 7, 7, 255]);
    }

    #[test]
    fn damaged_and_oversized_files_are_replaced_and_reported() {
        let files = [
            ("main.bmp", b"BM not an image".to_vec()),
            ("text.bmp", vec![0; MAX_ENTRY_BYTES as usize + 1]),
            ("posbar.bmp", bmp(MAX_SHEET_SIDE + 1, 1, [9, 9, 9])),
        ];
        let mut skin = Skin::from_wsz(&wsz(&files), Some(&base())).unwrap();
        skin.damaged.sort();
        assert_eq!(skin.damaged, ["main.bmp", "posbar.bmp", "text.bmp"]);
        for sheet in [Sheet::Main, Sheet::Text, Sheet::PosBar] {
            assert_eq!(color(&skin, sheet), [1, 2, 3, 255]);
        }
    }

    #[test]
    fn a_file_that_is_not_a_zip_is_an_error() {
        assert!(matches!(Skin::from_wsz(b"hello", Some(&base())), Err(SkinError::Archive(_))));
    }

    #[test]
    fn playlist_style_keeps_defaults_for_invalid_values() {
        let style = parse_pledit("[Text]\r\nNormal=#102030\r\nCurrent = 405060 ;x\r\nNormalBG=red\r\nFont=Arial\r\n");
        assert_eq!(style.normal, [0x10, 0x20, 0x30]);
        assert_eq!(style.current, [0x40, 0x50, 0x60]);
        assert_eq!(style.normal_bg, PlaylistStyle::default().normal_bg);
        assert_eq!(style.font.as_deref(), Some("Arial"));
    }

    #[test]
    fn analyzer_colors_skip_comments_and_complete_short_files() {
        let colors = parse_viscolor("// colors 1,2,3\n10,20,30, // 0\n 40 50 60\n");
        assert_eq!(colors[..2], [[10, 20, 30], [40, 50, 60]]);
        assert_eq!(colors[2..], DEFAULT_VIS_COLORS[2..]);
    }

    /// WSZ_SKIN=/path/to/skin.wsz cargo test -- --ignored
    #[test]
    #[ignore = "needs a real skin file"]
    fn reads_a_real_skin() {
        let path = std::env::var("WSZ_SKIN").unwrap();
        let skin = Skin::from_wsz(&std::fs::read(path).unwrap(), None).unwrap();
        assert!(skin.damaged.is_empty());
        assert_eq!(skin.sheet(Sheet::Main).unwrap().dimensions(), (275, 116));
        assert_eq!(skin.vis_colors, DEFAULT_VIS_COLORS);
        assert_eq!(skin.letters.len(), 26);
        assert_eq!(skin.window.item_text, [0, 255, 0]);
        assert_eq!(skin.playlist, PlaylistStyle { font: Some("Arial".into()), ..Default::default() });
    }
}
