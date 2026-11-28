//! Load and map the active Omarchy theme palette (`colors.toml`).

use std::{
    env, fs,
    path::{Path, PathBuf},
};

use anyhow::{Result, bail};

use crate::vt::DEFAULT_FG;

const THEME_REL_PATH: &str = ".local/state/omarchy/current/theme/colors.toml";
const MIN_ACCENT_LUMINANCE_DIFF: f64 = 0.2;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Mode {
    Dark,
    Light,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum BackgroundMode {
    #[default]
    Auto,
    Black,
    Theme,
    Color([u8; 3]),
}

impl BackgroundMode {
    pub fn parse(value: &str) -> Result<Self> {
        let trimmed = value.trim();
        if trimmed.eq_ignore_ascii_case("auto") {
            return Ok(Self::Auto);
        }
        if trimmed.eq_ignore_ascii_case("black") {
            return Ok(Self::Black);
        }
        if trimmed.eq_ignore_ascii_case("theme") {
            return Ok(Self::Theme);
        }
        if let Some(hex) = trimmed.strip_prefix('#')
            && hex.len() == 6
            && let Some(rgb) = parse_hex_rgb(hex)
        {
            return Ok(Self::Color(rgb));
        }
        bail!("--background expects auto|black|theme|#rrggbb, got '{value}'");
    }

    pub fn resolve(self, palette: Option<&Palette>) -> [u8; 3] {
        match self {
            Self::Black => [0, 0, 0],
            Self::Color(rgb) => rgb,
            Self::Theme => palette.map_or([0, 0, 0], |p| p.background),
            Self::Auto => match palette {
                Some(p) if p.mode == Mode::Light => p.background,
                _ => [0, 0, 0],
            },
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Palette {
    pub mode: Mode,
    pub background: [u8; 3],
    pub foreground: [u8; 3],
    pub bright_foreground: Option<[u8; 3]>,
    pub accent: [u8; 3],
    pub red: Option<[u8; 3]>,
    pub orange: Option<[u8; 3]>,
    pub yellow: Option<[u8; 3]>,
    pub green: Option<[u8; 3]>,
    pub blue: Option<[u8; 3]>,
    pub magenta: Option<[u8; 3]>,
}

impl Palette {
    /// Two-stop final gradient `[start, end]` for ttfx effects.
    ///
    /// Uses `[accent, bright_foreground (fallback foreground)]`, unless `accent`
    /// has too little luminance contrast against `background` and `foreground`
    /// improves on it, in which case it falls back to
    /// `[foreground, bright_foreground (fallback foreground)]`.
    pub fn stops(&self, background: [u8; 3]) -> [[u8; 3]; 2] {
        let end = self.bright_foreground.unwrap_or(self.foreground);
        let bg_lum = relative_luminance(background);
        let accent_diff = (relative_luminance(self.accent) - bg_lum).abs();
        let fg_diff = (relative_luminance(self.foreground) - bg_lum).abs();
        if accent_diff < MIN_ACCENT_LUMINANCE_DIFF && fg_diff > accent_diff {
            [self.foreground, end]
        } else {
            [self.accent, end]
        }
    }

    /// Rainbow gradient stops for `colorshift`, skipping missing keys.
    ///
    /// Returns `None` if fewer than 3 rainbow keys are available; callers can
    /// fall back to `stops` or ttfx's built-in gradient.
    pub fn rainbow(&self) -> Option<Vec<[u8; 3]>> {
        let colors: Vec<[u8; 3]> = [
            self.red,
            self.orange,
            self.yellow,
            self.green,
            self.blue,
            self.magenta,
        ]
        .into_iter()
        .flatten()
        .collect();
        (colors.len() >= 3).then_some(colors)
    }

    /// Rainbow stops for `colorshift`, falling back to `stops` when fewer than
    /// 3 rainbow keys are present.
    pub fn colorshift_stops(&self, background: [u8; 3]) -> Vec<[u8; 3]> {
        self.rainbow()
            .unwrap_or_else(|| self.stops(background).to_vec())
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResolvedTheme {
    pub palette: Option<Palette>,
    pub background: [u8; 3],
    pub default_fg: [u8; 3],
}

impl ResolvedTheme {
    pub fn disabled() -> Self {
        Self {
            palette: None,
            background: [0, 0, 0],
            default_fg: DEFAULT_FG,
        }
    }

    pub fn resolve(no_theme: bool, background_mode: BackgroundMode) -> Self {
        if no_theme {
            return Self::disabled();
        }
        Self::from_palette(load(), background_mode)
    }

    pub fn from_palette(palette: Option<Palette>, background_mode: BackgroundMode) -> Self {
        let background = background_mode.resolve(palette.as_ref());
        let default_fg = palette.as_ref().map_or(DEFAULT_FG, |p| p.foreground);
        Self {
            palette,
            background,
            default_fg,
        }
    }
}

pub fn load() -> Option<Palette> {
    let home = env::var_os("HOME")?;
    load_from_path(&PathBuf::from(home).join(THEME_REL_PATH))
}

pub fn load_from_path(path: &Path) -> Option<Palette> {
    let contents = fs::read_to_string(path).ok()?;
    parse(&contents)
}

pub fn parse(contents: &str) -> Option<Palette> {
    let mut mode: Option<Mode> = None;
    let mut background: Option<[u8; 3]> = None;
    let mut foreground: Option<[u8; 3]> = None;
    let mut bright_foreground: Option<[u8; 3]> = None;
    let mut accent: Option<[u8; 3]> = None;
    let mut red: Option<[u8; 3]> = None;
    let mut orange: Option<[u8; 3]> = None;
    let mut yellow: Option<[u8; 3]> = None;
    let mut green: Option<[u8; 3]> = None;
    let mut blue: Option<[u8; 3]> = None;
    let mut magenta: Option<[u8; 3]> = None;

    for raw_line in contents.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with('[') {
            continue;
        }
        let (key, raw_value) = line.split_once('=')?;
        let key = key.trim();
        let value = parse_toml_value(raw_value)?;
        match key {
            "mode" => {
                if value.eq_ignore_ascii_case("dark") {
                    mode = Some(Mode::Dark);
                } else if value.eq_ignore_ascii_case("light") {
                    mode = Some(Mode::Light);
                } else {
                    return None;
                }
            }
            "background" => background = Some(parse_color(value)?),
            "foreground" => foreground = Some(parse_color(value)?),
            "accent" => accent = Some(parse_color(value)?),
            "bright_foreground" => bright_foreground = parse_color(value),
            "red" => red = parse_color(value),
            "orange" => orange = parse_color(value),
            "yellow" => yellow = parse_color(value),
            "green" => green = parse_color(value),
            "blue" => blue = parse_color(value),
            "magenta" => magenta = parse_color(value),
            _ => {}
        }
    }

    let background = background?;
    let foreground = foreground?;
    let accent = accent?;
    let mode = mode.unwrap_or_else(|| {
        if relative_luminance(background) > 0.5 {
            Mode::Light
        } else {
            Mode::Dark
        }
    });

    Some(Palette {
        mode,
        background,
        foreground,
        bright_foreground,
        accent,
        red,
        orange,
        yellow,
        green,
        blue,
        magenta,
    })
}

fn parse_toml_value(raw: &str) -> Option<&str> {
    let trimmed = raw.trim_start();
    if let Some(rest) = trimmed.strip_prefix('"') {
        let end = rest.find('"')?;
        let trailing = rest[end + 1..].trim();
        if !trailing.is_empty() && !trailing.starts_with('#') {
            return None;
        }
        return Some(rest[..end].trim());
    }
    if let Some(rest) = trimmed.strip_prefix('\'') {
        let end = rest.find('\'')?;
        let trailing = rest[end + 1..].trim();
        if !trailing.is_empty() && !trailing.starts_with('#') {
            return None;
        }
        return Some(rest[..end].trim());
    }
    let without_comment = match trimmed.find(" #").or_else(|| trimmed.find("\t#")) {
        Some(idx) => &trimmed[..idx],
        None => trimmed,
    };
    let value = without_comment.trim();
    (!value.is_empty()).then_some(value)
}

/// Parse `#rrggbb`, `#rrggbbaa`, `0xRRGGBB`, `0xAARRGGBB`, `rgb(r,g,b)`,
/// `rgba(r,g,b,a)` (and Hyprland's `rgb(rrggbb)` / `rgba(rrggbbaa)`). Alpha is ignored.
pub fn parse_color(raw: &str) -> Option<[u8; 3]> {
    let s = raw.trim();
    if let Some(hex) = s.strip_prefix('#') {
        return match hex.len() {
            6 => parse_hex_rgb(hex),
            8 => parse_hex_rgb(&hex[..6]).filter(|_| parse_hex_byte(&hex[6..8]).is_some()),
            _ => None,
        };
    }
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        return match hex.len() {
            6 => parse_hex_rgb(hex),
            8 => parse_hex_rgb(&hex[2..8]).filter(|_| parse_hex_byte(&hex[..2]).is_some()),
            _ => None,
        };
    }
    if s.len() >= 5 && s[..4].eq_ignore_ascii_case("rgb(") && s.ends_with(')') {
        let inner = s[4..s.len() - 1].trim();
        if !inner.contains(',') && inner.len() == 6 {
            return parse_hex_rgb(inner);
        }
        let parts: Vec<&str> = inner.split(',').map(str::trim).collect();
        if parts.len() != 3 {
            return None;
        }
        return Some([
            parts[0].parse().ok()?,
            parts[1].parse().ok()?,
            parts[2].parse().ok()?,
        ]);
    }
    if s.len() >= 6 && s[..5].eq_ignore_ascii_case("rgba(") && s.ends_with(')') {
        let inner = s[5..s.len() - 1].trim();
        if !inner.contains(',') && inner.len() == 8 {
            return parse_hex_rgb(&inner[..6]).filter(|_| parse_hex_byte(&inner[6..8]).is_some());
        }
        let parts: Vec<&str> = inner.split(',').map(str::trim).collect();
        if parts.len() != 4 {
            return None;
        }
        let alpha = parts[3].strip_suffix('%').unwrap_or(parts[3]).trim();
        let alpha_val: f64 = alpha.parse().ok()?;
        if !alpha_val.is_finite() || alpha_val < 0.0 {
            return None;
        }
        return Some([
            parts[0].parse().ok()?,
            parts[1].parse().ok()?,
            parts[2].parse().ok()?,
        ]);
    }
    None
}

fn parse_hex_rgb(hex: &str) -> Option<[u8; 3]> {
    if hex.len() != 6 || !hex.is_ascii() {
        return None;
    }
    Some([
        parse_hex_byte(&hex[0..2])?,
        parse_hex_byte(&hex[2..4])?,
        parse_hex_byte(&hex[4..6])?,
    ])
}

fn parse_hex_byte(hex: &str) -> Option<u8> {
    if hex.len() != 2 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u8::from_str_radix(hex, 16).ok()
}

pub fn format_hex(rgb: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2])
}

/// WCAG 2.x relative luminance in `[0.0, 1.0]`.
pub fn relative_luminance(rgb: [u8; 3]) -> f64 {
    let channel = |c: u8| {
        let s = f64::from(c) / 255.0;
        if s <= 0.04045 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(rgb[0]) + 0.7152 * channel(rgb[1]) + 0.0722 * channel(rgb[2])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_supported_color_formats() {
        assert_eq!(parse_color("#7aa2f7"), Some([0x7a, 0xa2, 0xf7]));
        assert_eq!(parse_color("  #AABBCC  "), Some([0xaa, 0xbb, 0xcc]));
        assert_eq!(parse_color("#112233ff"), Some([0x11, 0x22, 0x33]));
        assert_eq!(parse_color("0x7AA2F7"), Some([0x7a, 0xa2, 0xf7]));
        assert_eq!(parse_color("0xff112233"), Some([0x11, 0x22, 0x33]));
        assert_eq!(parse_color("0X80ABCDEF"), Some([0xab, 0xcd, 0xef]));
        assert_eq!(parse_color("rgb(12, 34, 56)"), Some([12, 34, 56]));
        assert_eq!(parse_color("RGB(0,255,128)"), Some([0, 255, 128]));
        assert_eq!(parse_color("rgba(10, 20, 30, 0.5)"), Some([10, 20, 30]));
        assert_eq!(parse_color("rgba(10,20,30,50%)"), Some([10, 20, 30]));
        assert_eq!(parse_color("rgb(7aa2f7)"), Some([0x7a, 0xa2, 0xf7]));
        assert_eq!(parse_color("rgba(7aa2f7ee)"), Some([0x7a, 0xa2, 0xf7]));
    }

    #[test]
    fn rejects_invalid_colors() {
        for bad in [
            "",
            "#fff",
            "#12345g",
            "123456",
            "0x1234",
            "0x1234567890",
            "rgb(256, 0, 0)",
            "rgb(1, 2)",
            "rgba(1, 2, 3)",
            "rgba(1, 2, 3, nope)",
            "rgba(1, 2, 3, -0.5)",
            "hsl(0, 100%, 50%)",
        ] {
            assert_eq!(parse_color(bad), None, "expected '{bad}' to fail");
        }
    }

    #[test]
    fn parses_palette_with_comments_and_missing_optional_keys() {
        let toml = r##"
            # Omarchy colors
            mode = "dark"
            background = "0x1a1b26" # inline comment
            foreground = 'rgb(169, 177, 214)'
            accent = "rgba(122, 162, 247, 0.9)"
            red = "#f7768e"
            yellow = "#e0af68"
            blue = "#7aa2f7"
            unknown_key = "whatever"
        "##;
        let palette = parse(toml).expect("valid palette");
        assert_eq!(palette.mode, Mode::Dark);
        assert_eq!(palette.background, [0x1a, 0x1b, 0x26]);
        assert_eq!(palette.foreground, [169, 177, 214]);
        assert_eq!(palette.accent, [122, 162, 247]);
        assert_eq!(palette.bright_foreground, None);
        assert_eq!(
            palette.rainbow(),
            Some(vec![
                [0xf7, 0x76, 0x8e],
                [0xe0, 0xaf, 0x68],
                [0x7a, 0xa2, 0xf7]
            ])
        );
    }

    #[test]
    fn missing_or_garbled_file_falls_back_to_none() {
        assert_eq!(
            load_from_path(Path::new("/nonexistent/omarchy/colors.toml")),
            None
        );
        assert_eq!(parse(""), None);
        assert_eq!(parse("not valid toml at all"), None);
        assert_eq!(
            parse("background = \"#000000\"\nforeground = \"#ffffff\"\n"),
            None
        );
        assert_eq!(
            parse("background = \"nope\"\nforeground = \"#ffffff\"\naccent = \"#112233\"\n"),
            None
        );
        assert_eq!(
            parse(
                "mode = \"neon\"\nbackground = \"#000000\"\nforeground = \"#ffffff\"\naccent = \"#112233\"\n"
            ),
            None
        );
    }

    #[test]
    fn resolves_background_modes() {
        let dark = parse(
            r##"
            mode = "dark"
            background = "#1a1b26"
            foreground = "#a9b1d6"
            accent = "#7aa2f7"
        "##,
        )
        .unwrap();
        let light = parse(
            r##"
            mode = "light"
            background = "#eff1f5"
            foreground = "#4c4f69"
            accent = "#1e66f5"
        "##,
        )
        .unwrap();

        assert_eq!(BackgroundMode::Auto.resolve(Some(&dark)), [0, 0, 0]);
        assert_eq!(
            BackgroundMode::Auto.resolve(Some(&light)),
            [0xef, 0xf1, 0xf5]
        );
        assert_eq!(BackgroundMode::Auto.resolve(None), [0, 0, 0]);

        assert_eq!(BackgroundMode::Black.resolve(Some(&light)), [0, 0, 0]);
        assert_eq!(
            BackgroundMode::Theme.resolve(Some(&dark)),
            [0x1a, 0x1b, 0x26]
        );
        assert_eq!(
            BackgroundMode::Theme.resolve(Some(&light)),
            [0xef, 0xf1, 0xf5]
        );
        assert_eq!(BackgroundMode::Theme.resolve(None), [0, 0, 0]);
        assert_eq!(
            BackgroundMode::Color([1, 2, 3]).resolve(Some(&dark)),
            [1, 2, 3]
        );
        assert_eq!(BackgroundMode::Color([1, 2, 3]).resolve(None), [1, 2, 3]);
    }

    #[test]
    fn low_contrast_accent_falls_back_to_foreground() {
        let dark_low_contrast = parse(
            r##"
            mode = "dark"
            background = "#101010"
            foreground = "#cccccc"
            bright_foreground = "#ffffff"
            accent = "#1c1c1c"
        "##,
        )
        .unwrap();
        assert_eq!(
            dark_low_contrast.stops([0, 0, 0]),
            [[0xcc, 0xcc, 0xcc], [0xff, 0xff, 0xff]]
        );

        let light_low_contrast = parse(
            r##"
            mode = "light"
            background = "#ffffff"
            foreground = "#111111"
            accent = "#efefef"
        "##,
        )
        .unwrap();
        assert_eq!(
            light_low_contrast.stops([0xff, 0xff, 0xff]),
            [[0x11, 0x11, 0x11], [0x11, 0x11, 0x11]]
        );

        let high_contrast = parse(
            r##"
            mode = "dark"
            background = "#1a1b26"
            foreground = "#a9b1d6"
            bright_foreground = "#c0caf5"
            accent = "#7aa2f7"
        "##,
        )
        .unwrap();
        assert_eq!(
            high_contrast.stops([0, 0, 0]),
            [[0x7a, 0xa2, 0xf7], [0xc0, 0xca, 0xf5]]
        );

        // Light theme forced onto black background: accent (#6e6e6e) is still
        // better contrast than black foreground (#000000), so keep accent.
        let white_on_black = parse(
            r##"
            mode = "light"
            background = "#ffffff"
            foreground = "#000000"
            bright_foreground = "#000000"
            accent = "#6e6e6e"
        "##,
        )
        .unwrap();
        assert_eq!(
            white_on_black.stops([0, 0, 0]),
            [[0x6e, 0x6e, 0x6e], [0x00, 0x00, 0x00]]
        );
    }

    #[test]
    fn rainbow_falls_back_to_stops_when_fewer_than_three_keys() {
        let minimal = parse(
            r##"
            mode = "dark"
            background = "#1a1b26"
            foreground = "#a9b1d6"
            bright_foreground = "#c0caf5"
            accent = "#7aa2f7"
            red = "#f7768e"
            blue = "#7aa2f7"
        "##,
        )
        .unwrap();
        assert_eq!(minimal.rainbow(), None);
        assert_eq!(
            minimal.colorshift_stops([0, 0, 0]),
            vec![[0x7a, 0xa2, 0xf7], [0xc0, 0xca, 0xf5]]
        );
    }

    #[test]
    fn background_mode_parsing() {
        assert_eq!(BackgroundMode::parse("auto").unwrap(), BackgroundMode::Auto);
        assert_eq!(
            BackgroundMode::parse("BLACK").unwrap(),
            BackgroundMode::Black
        );
        assert_eq!(
            BackgroundMode::parse("theme").unwrap(),
            BackgroundMode::Theme
        );
        assert_eq!(
            BackgroundMode::parse("#1a2b3c").unwrap(),
            BackgroundMode::Color([0x1a, 0x2b, 0x3c])
        );
        assert!(BackgroundMode::parse("1a2b3c").is_err());
        assert!(BackgroundMode::parse("purple").is_err());
    }
}
