//! Load and map the active Omarchy theme palette (`colors.toml`).

use std::{
    env, fs,
    io::Read,
    path::{Path, PathBuf},
};

use anyhow::{Result, bail};

use crate::vt::DEFAULT_FG;

const THEME_REL_PATH: &str = ".local/state/omarchy/current/theme/colors.toml";
const MAX_THEME_FILE_BYTES: u64 = 64 * 1024;
const MIN_CONTRAST_RATIO: f64 = 3.0;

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
    /// Prefers `[accent, bright_foreground (fallback foreground)]` and ensures
    /// both stops meet the WCAG contrast threshold (`>= 3.0`) against `background`,
    /// falling back to other contrasting palette colours or a background-inverse
    /// fallback (`#ffffff` / `#000000`).
    pub fn stops(&self, background: [u8; 3]) -> [[u8; 3]; 2] {
        let start = pick_contrasting(
            &[
                Some(self.accent),
                Some(self.foreground),
                self.bright_foreground,
                Some(self.background),
            ],
            background,
        );
        let end = pick_contrasting(
            &[
                self.bright_foreground,
                Some(self.foreground),
                Some(self.background),
                Some(self.accent),
            ],
            background,
        );
        [start, end]
    }

    /// Default foreground for unstyled cells, checked for WCAG contrast (`>= 3.0`)
    /// against `background`.
    pub fn default_fg(&self, background: [u8; 3]) -> [u8; 3] {
        pick_contrasting(
            &[
                Some(self.foreground),
                self.bright_foreground,
                Some(self.background),
                Some(self.accent),
            ],
            background,
        )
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
    pub fn resolve(no_theme: bool, background_mode: BackgroundMode) -> Self {
        Self::from_palette((!no_theme).then(load).flatten(), background_mode)
    }

    pub fn from_palette(palette: Option<Palette>, background_mode: BackgroundMode) -> Self {
        let background = background_mode.resolve(palette.as_ref());
        let default_fg = palette
            .as_ref()
            .map_or(DEFAULT_FG, |p| p.default_fg(background));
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
    let file = fs::File::open(path).ok()?;
    let mut bytes = Vec::new();
    file.take(MAX_THEME_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > MAX_THEME_FILE_BYTES {
        return None;
    }
    let contents = String::from_utf8(bytes).ok()?;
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
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') {
            break;
        }
        let Some((key, raw_value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        match key {
            "mode" => {
                let value = parse_toml_value(raw_value)?;
                if value.eq_ignore_ascii_case("dark") {
                    mode = Some(Mode::Dark);
                } else if value.eq_ignore_ascii_case("light") {
                    mode = Some(Mode::Light);
                } else {
                    return None;
                }
            }
            "background" => background = Some(parse_color(parse_toml_value(raw_value)?)?),
            "foreground" => foreground = Some(parse_color(parse_toml_value(raw_value)?)?),
            "accent" => accent = Some(parse_color(parse_toml_value(raw_value)?)?),
            "bright_foreground" => {
                bright_foreground = parse_toml_value(raw_value).and_then(parse_color);
            }
            "red" => red = parse_toml_value(raw_value).and_then(parse_color),
            "orange" => orange = parse_toml_value(raw_value).and_then(parse_color),
            "yellow" => yellow = parse_toml_value(raw_value).and_then(parse_color),
            "green" => green = parse_toml_value(raw_value).and_then(parse_color),
            "blue" => blue = parse_toml_value(raw_value).and_then(parse_color),
            "magenta" => magenta = parse_toml_value(raw_value).and_then(parse_color),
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
        let trailing = rest.get(end + 1..)?.trim();
        if !trailing.is_empty() && !trailing.starts_with('#') {
            return None;
        }
        return Some(rest.get(..end)?.trim());
    }
    if let Some(rest) = trimmed.strip_prefix('\'') {
        let end = rest.find('\'')?;
        let trailing = rest.get(end + 1..)?.trim();
        if !trailing.is_empty() && !trailing.starts_with('#') {
            return None;
        }
        return Some(rest.get(..end)?.trim());
    }
    let without_comment = match trimmed.find(" #").or_else(|| trimmed.find("\t#")) {
        Some(idx) => trimmed.get(..idx)?,
        None => trimmed,
    };
    let value = without_comment.trim();
    (!value.is_empty()).then_some(value)
}

/// Parse `#rrggbb`, `#rrggbbaa`, `0xRRGGBB`, `0xAARRGGBB`, `rgb(r,g,b)`,
/// `rgba(r,g,b,a)` (and Hyprland's `rgb(rrggbb)` / `rgba(rrggbbaa)`). Alpha is ignored.
pub fn parse_color(raw: &str) -> Option<[u8; 3]> {
    let s = raw.trim();
    if !s.is_ascii() {
        return None;
    }
    if let Some(hex) = s.strip_prefix('#') {
        return match hex.len() {
            6 => parse_hex_rgb(hex),
            8 => {
                parse_hex_byte(hex.get(6..8)?)?;
                parse_hex_rgb(hex.get(..6)?)
            }
            _ => None,
        };
    }
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        return match hex.len() {
            6 => parse_hex_rgb(hex),
            8 => {
                parse_hex_byte(hex.get(..2)?)?;
                parse_hex_rgb(hex.get(2..8)?)
            }
            _ => None,
        };
    }
    if let Some(prefix) = s.get(..4)
        && prefix.eq_ignore_ascii_case("rgb(")
        && let Some(inner) = s.get(4..s.len().checked_sub(1)?)
        && s.ends_with(')')
    {
        let inner = inner.trim();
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
    if let Some(prefix) = s.get(..5)
        && prefix.eq_ignore_ascii_case("rgba(")
        && let Some(inner) = s.get(5..s.len().checked_sub(1)?)
        && s.ends_with(')')
    {
        let inner = inner.trim();
        if !inner.contains(',') && inner.len() == 8 {
            parse_hex_byte(inner.get(6..8)?)?;
            return parse_hex_rgb(inner.get(..6)?);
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
        parse_hex_byte(hex.get(0..2)?)?,
        parse_hex_byte(hex.get(2..4)?)?,
        parse_hex_byte(hex.get(4..6)?)?,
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

/// WCAG 2.x contrast ratio in `[1.0, 21.0]`.
pub fn contrast_ratio(a: [u8; 3], b: [u8; 3]) -> f64 {
    let la = relative_luminance(a);
    let lb = relative_luminance(b);
    let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

fn inverse_fallback(background: [u8; 3]) -> [u8; 3] {
    if contrast_ratio([0xff; 3], background) >= contrast_ratio([0; 3], background) {
        [0xff; 3]
    } else {
        [0; 3]
    }
}

fn pick_contrasting(candidates: &[Option<[u8; 3]>], background: [u8; 3]) -> [u8; 3] {
    for color in candidates.iter().flatten().copied() {
        if contrast_ratio(color, background) >= MIN_CONTRAST_RATIO {
            return color;
        }
    }
    inverse_fallback(background)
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
    fn wcag_contrast_checks_both_stops_and_default_fg() {
        assert!((contrast_ratio([0xff; 3], [0; 3]) - 21.0).abs() < 1e-6);
        assert!((contrast_ratio([0x12, 0x34, 0x56], [0x12, 0x34, 0x56]) - 1.0).abs() < 1e-6);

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

        // White theme: auto resolves to white bg, keeping [#6e6e6e, #000000] and #000000 default_fg.
        let white = parse(
            r##"
            mode = "light"
            background = "#ffffff"
            foreground = "#000000"
            bright_foreground = "#000000"
            accent = "#6e6e6e"
        "##,
        )
        .unwrap();
        let white_auto = ResolvedTheme::from_palette(Some(white.clone()), BackgroundMode::Auto);
        assert_eq!(white_auto.background, [0xff, 0xff, 0xff]);
        assert_eq!(
            white.stops(white_auto.background),
            [[0x6e, 0x6e, 0x6e], [0x00, 0x00, 0x00]]
        );
        assert_eq!(white_auto.default_fg, [0x00, 0x00, 0x00]);

        // White theme forced onto black background: bright_foreground/foreground (#000000)
        // fail contrast, so end stop and default_fg fall back to #ffffff.
        let white_black = ResolvedTheme::from_palette(Some(white.clone()), BackgroundMode::Black);
        assert_eq!(white_black.background, [0, 0, 0]);
        let white_black_stops = white.stops(white_black.background);
        assert_eq!(white_black_stops, [[0x6e, 0x6e, 0x6e], [0xff, 0xff, 0xff]]);
        assert_eq!(white_black.default_fg, [0xff, 0xff, 0xff]);
        assert!(contrast_ratio(white_black_stops[0], [0, 0, 0]) >= MIN_CONTRAST_RATIO);
        assert!(contrast_ratio(white_black_stops[1], [0, 0, 0]) >= MIN_CONTRAST_RATIO);
        assert!(contrast_ratio(white_black.default_fg, [0, 0, 0]) >= MIN_CONTRAST_RATIO);

        // Catppuccin Latte forced onto black background: accent (#1e66f5, ratio ~3.8) passes,
        // while #4c4f69 (ratio ~2.6) fails, so end stop and default_fg fall back to #eff1f5.
        let latte = parse(
            r##"
            mode = "light"
            background = "#eff1f5"
            foreground = "#4c4f69"
            bright_foreground = "#4c4f69"
            accent = "#1e66f5"
        "##,
        )
        .unwrap();
        let latte_black = ResolvedTheme::from_palette(Some(latte.clone()), BackgroundMode::Black);
        let latte_black_stops = latte.stops(latte_black.background);
        assert_eq!(latte_black_stops, [[0x1e, 0x66, 0xf5], [0xef, 0xf1, 0xf5]]);
        assert_eq!(latte_black.default_fg, [0xef, 0xf1, 0xf5]);
        assert!(contrast_ratio(latte_black_stops[0], [0, 0, 0]) >= MIN_CONTRAST_RATIO);
        assert!(contrast_ratio(latte_black_stops[1], [0, 0, 0]) >= MIN_CONTRAST_RATIO);
        assert!(contrast_ratio(latte_black.default_fg, [0, 0, 0]) >= MIN_CONTRAST_RATIO);

        // When every palette colour has < 3.0 contrast against a forced bg, fall back to inverse.
        let all_dark = parse(
            r##"
            mode = "dark"
            background = "#101010"
            foreground = "#202020"
            bright_foreground = "#222222"
            accent = "#181818"
        "##,
        )
        .unwrap();
        assert_eq!(
            all_dark.stops([0, 0, 0]),
            [[0xff, 0xff, 0xff], [0xff, 0xff, 0xff]]
        );
        assert_eq!(all_dark.default_fg([0, 0, 0]), [0xff, 0xff, 0xff]);
        assert_eq!(
            all_dark.stops([0xff, 0xff, 0xff]),
            [[0x18, 0x18, 0x18], [0x22, 0x22, 0x22]]
        );
    }

    #[test]
    fn no_theme_honors_explicit_hex_background_and_preserves_auto_black() {
        let default_no_theme = ResolvedTheme::resolve(true, BackgroundMode::Auto);
        assert_eq!(default_no_theme.palette, None);
        assert_eq!(default_no_theme.background, [0, 0, 0]);
        assert_eq!(default_no_theme.default_fg, DEFAULT_FG);

        let hex_no_theme = ResolvedTheme::resolve(true, BackgroundMode::Color([0x12, 0x34, 0x56]));
        assert_eq!(hex_no_theme.palette, None);
        assert_eq!(hex_no_theme.background, [0x12, 0x34, 0x56]);
        assert_eq!(hex_no_theme.default_fg, DEFAULT_FG);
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

    #[test]
    fn multibyte_values_do_not_panic_for_any_key() {
        for bad in [
            "──",
            "#──",
            "#──────",
            "0x──",
            "0x──ab",
            "rgb(──)",
            "rgba(──)",
            "🎨🎨🎨",
            "café",
        ] {
            assert_eq!(parse_color(bad), None, "expected '{bad}' to return None");
        }

        let base = "mode = \"dark\"\nbackground = \"#1a1b26\"\nforeground = \"#a9b1d6\"\naccent = \"#7aa2f7\"\n";
        for required_key in ["mode", "background", "foreground", "accent"] {
            let input = format!("{base}{required_key} = \"──\"\n");
            assert_eq!(
                parse(&input),
                None,
                "multibyte value in required key '{required_key}' should return None"
            );
        }
        for optional_key in [
            "bright_foreground",
            "red",
            "orange",
            "yellow",
            "green",
            "blue",
            "magenta",
        ] {
            let input = format!("{base}{optional_key} = \"──\"\n");
            let palette = parse(&input).expect("multibyte optional key should be skipped");
            assert_eq!(palette.accent, [0x7a, 0xa2, 0xf7]);
        }
    }

    #[test]
    fn stops_parsing_at_first_section_header() {
        let toml = r##"
            mode = "dark"
            background = "#1a1b26"
            foreground = "#a9b1d6"
            accent = "#7aa2f7"

            [waybar]
            background = "#ff0000"
            accent = "#00ff00"
            mode = "light"
        "##;
        let palette = parse(toml).expect("top-level palette");
        assert_eq!(palette.mode, Mode::Dark);
        assert_eq!(palette.background, [0x1a, 0x1b, 0x26]);
        assert_eq!(palette.accent, [0x7a, 0xa2, 0xf7]);
    }

    #[test]
    fn ignores_unrecognised_lines_when_required_keys_parse() {
        let toml = r##"
            mode = "dark"
            background = "#1a1b26"
            foreground = "#a9b1d6"
            accent = "#7aa2f7"
            stray_line_without_equals
            multi = [
              "foo",
              "bar",
            ]
            unterminated_unknown = "still ignored
        "##;
        let palette = parse(toml).expect("valid required keys");
        assert_eq!(palette.background, [0x1a, 0x1b, 0x26]);
        assert_eq!(palette.foreground, [0xa9, 0xb1, 0xd6]);
        assert_eq!(palette.accent, [0x7a, 0xa2, 0xf7]);
    }

    #[test]
    fn infers_mode_from_background_luminance_when_omitted() {
        let dark = parse(
            r##"
            background = "#1a1b26"
            foreground = "#a9b1d6"
            accent = "#7aa2f7"
        "##,
        )
        .unwrap();
        assert_eq!(dark.mode, Mode::Dark);

        let light = parse(
            r##"
            background = "#eff1f5"
            foreground = "#4c4f69"
            accent = "#1e66f5"
        "##,
        )
        .unwrap();
        assert_eq!(light.mode, Mode::Light);
    }

    #[test]
    fn enforces_size_cap_and_rejects_non_utf8_files() {
        use std::sync::atomic::{AtomicU64, Ordering};
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = env::temp_dir().join(format!("omarchy-theme-unit-{}-{id}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();

        let header = "mode = \"dark\"\nbackground = \"#1a1b26\"\nforeground = \"#a9b1d6\"\naccent = \"#7aa2f7\"\n";
        let at_cap_path = dir.join("at_cap.toml");
        let mut at_cap = header.to_owned();
        at_cap.push_str(&"#".repeat(MAX_THEME_FILE_BYTES as usize - at_cap.len()));
        assert_eq!(at_cap.len() as u64, MAX_THEME_FILE_BYTES);
        fs::write(&at_cap_path, &at_cap).unwrap();
        assert!(load_from_path(&at_cap_path).is_some());

        let over_cap_path = dir.join("over_cap.toml");
        at_cap.push('#');
        assert_eq!(at_cap.len() as u64, MAX_THEME_FILE_BYTES + 1);
        fs::write(&over_cap_path, &at_cap).unwrap();
        assert_eq!(load_from_path(&over_cap_path), None);

        let non_utf8_path = dir.join("non_utf8.toml");
        let mut bad_bytes = header.as_bytes().to_vec();
        bad_bytes.extend_from_slice(&[0xff, 0xfe, 0x80]);
        fs::write(&non_utf8_path, &bad_bytes).unwrap();
        assert_eq!(load_from_path(&non_utf8_path), None);

        let _ = fs::remove_dir_all(&dir);
    }
}
