use std::fs;
use std::path::PathBuf;

use slint::{Color, ComponentHandle};
use ui::{MainWindow, Theme, ThemePreset, ThemeRow};

const DEFAULT_BG: u32 = 0x11111b;
const DEFAULT_SURFACE: u32 = 0x1e1e2e;
const DEFAULT_TEXT: u32 = 0xcdd6f4;
const DEFAULT_ACCENT: u32 = 0x89b4fa;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ColorField {
    Background,
    Surface,
    Text,
    Accent,
}

impl ColorField {
    /// Translation key for the field name.
    pub fn label_key(self) -> &'static str {
        match self {
            Self::Background => "label_background",
            Self::Surface => "label_surface",
            Self::Text => "label_text",
            Self::Accent => "label_accent",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    const fn from_hex(hex: u32) -> Self {
        Self {
            r: ((hex >> 16) & 0xff) as u8,
            g: ((hex >> 8) & 0xff) as u8,
            b: (hex & 0xff) as u8,
        }
    }

    pub fn parse_hex(input: &str) -> Option<Self> {
        let text = input.trim();
        let text = text.strip_prefix('#').unwrap_or(text);
        if !text.is_ascii() {
            return None;
        }
        let bytes = text.as_bytes();
        match bytes.len() {
            3 => {
                let r = hex_digit(bytes[0])? * 17;
                let g = hex_digit(bytes[1])? * 17;
                let b = hex_digit(bytes[2])? * 17;
                Some(Self::new(r, g, b))
            }
            6 => {
                let r = hex_digit(bytes[0])? * 16 + hex_digit(bytes[1])?;
                let g = hex_digit(bytes[2])? * 16 + hex_digit(bytes[3])?;
                let b = hex_digit(bytes[4])? * 16 + hex_digit(bytes[5])?;
                Some(Self::new(r, g, b))
            }
            _ => None,
        }
    }

    pub fn to_hex(self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
    }

    fn to_color(self) -> Color {
        Color::from_rgb_u8(self.r, self.g, self.b)
    }

    fn mix(self, other: Self, amount: f32) -> Self {
        fn channel(a: u8, b: u8, amount: f32) -> u8 {
            (a as f32 + (b as f32 - a as f32) * amount)
                .round()
                .clamp(0.0, 255.0) as u8
        }
        Self::new(
            channel(self.r, other.r, amount),
            channel(self.g, other.g, amount),
            channel(self.b, other.b, amount),
        )
    }

    fn luminance(self) -> f32 {
        (0.2126 * self.r as f32 + 0.7152 * self.g as f32 + 0.0722 * self.b as f32) / 255.0
    }
}

fn hex_digit(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct BaseTheme {
    pub bg: Rgb,
    pub surface: Rgb,
    pub text: Rgb,
    pub accent: Rgb,
}

impl BaseTheme {
    const fn from_hex(bg: u32, surface: u32, text: u32, accent: u32) -> Self {
        Self {
            bg: Rgb::from_hex(bg),
            surface: Rgb::from_hex(surface),
            text: Rgb::from_hex(text),
            accent: Rgb::from_hex(accent),
        }
    }
}

struct Palette {
    window_bg: Rgb,
    sidebar_bg: Rgb,
    surface: Rgb,
    surface_hover: Rgb,
    table_header_bg: Rgb,
    table_row_alt: Rgb,
    border: Rgb,
    text: Rgb,
    text_dim: Rgb,
    text_faint: Rgb,
    accent: Rgb,
    accent_hover: Rgb,
    on_accent: Rgb,
    good: Rgb,
    caution: Rgb,
    bad: Rgb,
    unknown: Rgb,
    banner_bg: Rgb,
}

impl Palette {
    fn from_base(base: &BaseTheme) -> Self {
        let dark = base.bg.luminance() < 0.5;
        let sidebar_bg = base.bg.mix(base.surface, 0.55);
        let surface_hover = base.surface.mix(base.text, 0.07);
        let border = base.surface.mix(base.text, 0.11);
        let table_row_alt = base.surface.mix(base.text, 0.035);
        let text_dim = base.text.mix(base.bg, 0.22);
        let text_faint = base.text.mix(base.bg, 0.48);
        let accent_hover = base.accent.mix(base.text, 0.4);
        let on_accent = if base.accent.luminance() > 0.55 {
            Rgb::new(17, 17, 27)
        } else {
            Rgb::new(255, 255, 255)
        };
        let (good, caution, bad, unknown) = if dark {
            (
                Rgb::new(166, 227, 161),
                Rgb::new(249, 226, 175),
                Rgb::new(243, 139, 168),
                Rgb::new(147, 153, 178),
            )
        } else {
            (
                Rgb::new(30, 126, 52),
                Rgb::new(154, 103, 0),
                Rgb::new(198, 40, 40),
                Rgb::new(95, 102, 114),
            )
        };
        let banner_bg = base.surface.mix(caution, 0.15);
        Self {
            window_bg: base.bg,
            sidebar_bg,
            surface: base.surface,
            surface_hover,
            table_header_bg: sidebar_bg,
            table_row_alt,
            border,
            text: base.text,
            text_dim,
            text_faint,
            accent: base.accent,
            accent_hover,
            on_accent,
            good,
            caution,
            bad,
            unknown,
            banner_bg,
        }
    }
}

pub fn apply(ui: &MainWindow, base: &BaseTheme) {
    let p = Palette::from_base(base);
    let theme = ui.global::<Theme>();
    theme.set_window_bg(p.window_bg.to_color());
    theme.set_sidebar_bg(p.sidebar_bg.to_color());
    theme.set_surface(p.surface.to_color());
    theme.set_surface_alt(p.table_header_bg.to_color());
    theme.set_surface_hover(p.surface_hover.to_color());
    theme.set_table_header_bg(p.table_header_bg.to_color());
    theme.set_table_row_alt(p.table_row_alt.to_color());
    theme.set_border(p.border.to_color());
    theme.set_text(p.text.to_color());
    theme.set_text_dim(p.text_dim.to_color());
    theme.set_text_faint(p.text_faint.to_color());
    theme.set_accent(p.accent.to_color());
    theme.set_accent_hover(p.accent_hover.to_color());
    theme.set_on_accent(p.on_accent.to_color());
    theme.set_good(p.good.to_color());
    theme.set_caution(p.caution.to_color());
    theme.set_bad(p.bad.to_color());
    theme.set_unknown(p.unknown.to_color());
    theme.set_banner_bg(p.banner_bg.to_color());
    theme.set_banner_border(p.caution.to_color());
    theme.set_banner_text(p.caution.to_color());
}

pub struct Preset {
    pub name: &'static str,
    pub base: BaseTheme,
}

static PRESETS: &[Preset] = &[
    Preset {
        name: "Default",
        base: BaseTheme::from_hex(DEFAULT_BG, DEFAULT_SURFACE, DEFAULT_TEXT, DEFAULT_ACCENT),
    },
    Preset {
        name: "White on dark",
        base: BaseTheme::from_hex(0x0f1117, 0x1b1f2a, 0xf4f5f7, 0xffffff),
    },
    Preset {
        name: "Black on light",
        base: BaseTheme::from_hex(0xf7f7f8, 0xffffff, 0x111318, 0x18181b),
    },
    Preset {
        name: "Blue accent",
        base: BaseTheme::from_hex(0x0f1420, 0x172033, 0xe6eefc, 0x3b82f6),
    },
    Preset {
        name: "Catppuccin Latte",
        base: BaseTheme::from_hex(0xeff1f5, 0xffffff, 0x4c4f69, 0x7287fd),
    },
    Preset {
        name: "Catppuccin Frappé",
        base: BaseTheme::from_hex(0x303446, 0x414559, 0xc6d0f5, 0xca9ee6),
    },
    Preset {
        name: "Catppuccin Macchiato",
        base: BaseTheme::from_hex(0x24273a, 0x363a4f, 0xcad3f5, 0xc6a0f6),
    },
    Preset {
        name: "Catppuccin Mocha",
        base: BaseTheme::from_hex(0x1e1e2e, 0x313244, 0xcdd6f4, 0xcba6f7),
    },
    Preset {
        name: "Butter Cream",
        base: BaseTheme::from_hex(0xfbf3d5, 0xfffbea, 0x4a3d1f, 0xe6b93f),
    },
    Preset {
        name: "Mint Cream",
        base: BaseTheme::from_hex(0xe8f7ef, 0xf8fdf9, 0x25382d, 0x5cc79a),
    },
    Preset {
        name: "Olive Grove",
        base: BaseTheme::from_hex(0xf5f0d8, 0xfbf8e7, 0x3d3a18, 0xb3a13c),
    },
    Preset {
        name: "Violet Grid",
        base: BaseTheme::from_hex(0x2e254e, 0x3d3168, 0xece8ff, 0xb9a6ff),
    },
    Preset {
        name: "Violet Night",
        base: BaseTheme::from_hex(0x241f4d, 0x342c6a, 0xe8e3ff, 0x9b8cff),
    },
    Preset {
        name: "Android 13",
        base: BaseTheme::from_hex(0x0d1722, 0x16263a, 0xeef6ff, 0x8fd0f5),
    },
    Preset {
        name: "Nord",
        base: BaseTheme::from_hex(0x2e3440, 0x3b4252, 0xeceff4, 0x88c0d0),
    },
    Preset {
        name: "Dracula",
        base: BaseTheme::from_hex(0x282a36, 0x44475a, 0xf8f8f2, 0xbd93f9),
    },
    Preset {
        name: "Gruvbox",
        base: BaseTheme::from_hex(0x282828, 0x3c3836, 0xebdbb2, 0xfabd2f),
    },
    Preset {
        name: "Tokyo Night",
        base: BaseTheme::from_hex(0x1a1b26, 0x292e42, 0xc0caf5, 0x7aa2f7),
    },
    Preset {
        name: "Rosé",
        base: BaseTheme::from_hex(0x211417, 0x342126, 0xf8e1e4, 0xf2a7b8),
    },
    Preset {
        name: "Amoled Black",
        base: BaseTheme::from_hex(0x000000, 0x121212, 0xf5f5f5, 0xffffff),
    },
    Preset {
        name: "Ocean Teal",
        base: BaseTheme::from_hex(0x07201f, 0x0f3533, 0xdffcf5, 0x2dd4bf),
    },
    Preset {
        name: "Sunset",
        base: BaseTheme::from_hex(0x2b1914, 0x3c241c, 0xfbe7d8, 0xf08b55),
    },
    Preset {
        name: "Forest",
        base: BaseTheme::from_hex(0x0f1a14, 0x1a2e21, 0xe6f5ea, 0x6fcf97),
    },
    Preset {
        name: "Sakura",
        base: BaseTheme::from_hex(0xfdeef1, 0xfff8fa, 0x3b242b, 0xe88aa2),
    },
];

pub fn presets() -> &'static [Preset] {
    PRESETS
}

fn find_preset(name: &str) -> Option<usize> {
    PRESETS.iter().position(|preset| preset.name == name)
}

pub fn parse_custom(
    bg: &str,
    surface: &str,
    text: &str,
    accent: &str,
) -> Result<BaseTheme, ColorField> {
    Ok(BaseTheme {
        bg: parse_field(ColorField::Background, bg)?,
        surface: parse_field(ColorField::Surface, surface)?,
        text: parse_field(ColorField::Text, text)?,
        accent: parse_field(ColorField::Accent, accent)?,
    })
}

fn parse_field(field: ColorField, value: &str) -> Result<Rgb, ColorField> {
    Rgb::parse_hex(value).ok_or(field)
}

pub struct SavedTheme {
    pub base: BaseTheme,
    pub preset: Option<usize>,
}

pub fn default_theme() -> SavedTheme {
    SavedTheme {
        base: PRESETS[0].base,
        preset: Some(0),
    }
}

fn empty_preset() -> ThemePreset {
    ThemePreset {
        empty: true,
        index: -1,
        name: Default::default(),
        background: Color::from_rgb_u8(0, 0, 0),
        surface: Color::from_rgb_u8(0, 0, 0),
        surface_hover: Color::from_rgb_u8(0, 0, 0),
        accent: Color::from_rgb_u8(0, 0, 0),
        text: Color::from_rgb_u8(0, 0, 0),
        border: Color::from_rgb_u8(0, 0, 0),
    }
}

pub fn theme_rows() -> Vec<ThemeRow> {
    let cards: Vec<ThemePreset> = PRESETS
        .iter()
        .enumerate()
        .map(|(index, preset)| {
            let palette = Palette::from_base(&preset.base);
            ThemePreset {
                empty: false,
                index: index as i32,
                name: preset.name.into(),
                background: preset.base.bg.to_color(),
                surface: preset.base.surface.to_color(),
                surface_hover: palette.surface_hover.to_color(),
                accent: preset.base.accent.to_color(),
                text: preset.base.text.to_color(),
                border: palette.border.to_color(),
            }
        })
        .collect();

    let mut rows = Vec::new();
    let mut start = 0;
    while start < cards.len() {
        rows.push(ThemeRow {
            first: cards.get(start).cloned().unwrap_or_else(empty_preset),
            second: cards.get(start + 1).cloned().unwrap_or_else(empty_preset),
            third: cards.get(start + 2).cloned().unwrap_or_else(empty_preset),
        });
        start += 3;
    }
    rows
}

fn config_file() -> Option<PathBuf> {
    let base = match std::env::var_os("XDG_CONFIG_HOME") {
        Some(value) if !value.is_empty() => PathBuf::from(value),
        _ => {
            let home = std::env::var_os("HOME")?;
            PathBuf::from(home).join(".config")
        }
    };
    Some(base.join("crabdisk").join("theme.txt"))
}

pub fn load_saved() -> SavedTheme {
    let Some(path) = config_file() else {
        return default_theme();
    };
    let Ok(content) = fs::read_to_string(path) else {
        return default_theme();
    };
    parse_saved(&content).unwrap_or_else(default_theme)
}

fn parse_saved(content: &str) -> Option<SavedTheme> {
    let mut preset_name: Option<&str> = None;
    let mut bg: Option<&str> = None;
    let mut surface: Option<&str> = None;
    let mut text: Option<&str> = None;
    let mut accent: Option<&str> = None;

    for line in content.lines() {
        let line = line.trim();
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let value = value.trim();
        match key {
            "preset" => preset_name = Some(value),
            "bg" => bg = Some(value),
            "surface" => surface = Some(value),
            "text" => text = Some(value),
            "accent" => accent = Some(value),
            _ => {}
        }
    }

    let name = preset_name?;
    if name == "custom" {
        let base = parse_custom(bg?, surface?, text?, accent?).ok()?;
        Some(SavedTheme { base, preset: None })
    } else {
        let index = find_preset(name)?;
        Some(SavedTheme {
            base: PRESETS[index].base,
            preset: Some(index),
        })
    }
}

pub fn save_preset(name: &str) {
    let content = format!("preset={name}\n");
    write_config(&content);
}

pub fn save_custom(base: &BaseTheme) {
    let content = format!(
        "preset=custom\nbg={}\nsurface={}\ntext={}\naccent={}\n",
        base.bg.to_hex(),
        base.surface.to_hex(),
        base.text.to_hex(),
        base.accent.to_hex()
    );
    write_config(&content);
}

fn write_config(content: &str) {
    let Some(path) = config_file() else {
        return;
    };
    if let Some(parent) = path.parent() {
        if let Err(err) = fs::create_dir_all(parent) {
            eprintln!("crabdisk: could not create theme config directory: {err}");
            return;
        }
    }
    if let Err(err) = fs::write(&path, content) {
        eprintln!("crabdisk: could not save theme: {err}");
    }
}
