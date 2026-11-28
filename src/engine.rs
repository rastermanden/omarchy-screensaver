use anyhow::{Context, Result, anyhow, bail};
use clap::{CommandFactory, Parser};
use ttfx::{
    cli::Cli,
    engine::{
        canvas::Anchor,
        ctx::{Clock, EngineCtx},
        effect::Effect,
        terminal::TerminalConfig,
    },
    utils::{graphics::Color, rng::Rng},
};

use crate::{
    options::Options,
    theme::{Palette, ResolvedTheme, format_hex},
    vt::{self, Cell},
};

struct RunningEffect {
    ctx: EngineCtx,
    effect: Box<dyn Effect>,
    name: String,
}

pub struct Animation {
    input: String,
    options: Options,
    theme: ResolvedTheme,
    running: RunningEffect,
    cells: Vec<Cell>,
    pending_frame: Option<String>,
    cols: i32,
    rows: i32,
}

impl Animation {
    pub fn new(input: String, options: Options, cols: i32, rows: i32) -> Result<Self> {
        let theme = ResolvedTheme::resolve(options.no_theme, options.background);
        Self::with_theme(input, options, theme, cols, rows)
    }

    pub fn with_theme(
        input: String,
        options: Options,
        theme: ResolvedTheme,
        cols: i32,
        rows: i32,
    ) -> Result<Self> {
        let cols = cols.max(1);
        let rows = rows.max(1);
        let running = build_effect(&input, &options, &theme, cols, rows)?;
        let blank = Cell::blank(theme.default_fg);
        Ok(Self {
            input,
            options,
            theme,
            running,
            cells: vec![blank; cols as usize * rows as usize],
            pending_frame: None,
            cols,
            rows,
        })
    }

    pub fn resize(&mut self, cols: i32, rows: i32) -> Result<()> {
        let (cols, rows) = (cols.max(1), rows.max(1));
        if (cols, rows) == (self.cols, self.rows) {
            return Ok(());
        }
        self.cols = cols;
        self.rows = rows;
        self.cells.resize(
            cols as usize * rows as usize,
            Cell::blank(self.theme.default_fg),
        );
        self.pending_frame = None;
        self.running = build_effect(&self.input, &self.options, &self.theme, cols, rows)?;
        Ok(())
    }

    /// Advances and rasterizes exactly one ttfx simulation frame.
    /// Returns whether the resulting cell grid changed.
    pub fn advance(&mut self) -> Result<bool> {
        self.advance_deferred()?;
        self.rasterize_pending()
    }

    /// Advances the simulation while deferring VT parsing until presentation.
    pub fn advance_deferred(&mut self) -> Result<()> {
        self.pending_frame = Some(self.next_frame()?);
        Ok(())
    }

    /// Rasterizes the latest deferred frame, if any.
    pub fn rasterize_pending(&mut self) -> Result<bool> {
        let Some(frame) = self.pending_frame.take() else {
            return Ok(false);
        };
        vt::raster_with_default_fg(
            frame.as_bytes(),
            &mut self.cells,
            self.cols,
            self.rows,
            self.theme.default_fg,
        )
        .map_err(anyhow::Error::msg)
    }

    fn next_frame(&mut self) -> Result<String> {
        match self.running.effect.next_frame(&mut self.running.ctx) {
            Some(frame) => Ok(frame),
            None => {
                self.running = build_effect(
                    &self.input,
                    &self.options,
                    &self.theme,
                    self.cols,
                    self.rows,
                )?;
                self.running
                    .effect
                    .next_frame(&mut self.running.ctx)
                    .ok_or_else(|| anyhow!("ttfx effect '{}' produced no frame", self.running.name))
            }
        }
    }

    pub fn cells(&self) -> &[Cell] {
        &self.cells
    }

    pub fn cols(&self) -> i32 {
        self.cols
    }

    pub fn rows(&self) -> i32 {
        self.rows
    }

    pub fn effect_name(&self) -> &str {
        &self.running.name
    }

    pub fn background(&self) -> [u8; 3] {
        self.theme.background
    }

    pub fn theme(&self) -> &ResolvedTheme {
        &self.theme
    }
}

fn build_effect(
    input: &str,
    options: &Options,
    theme: &ResolvedTheme,
    cols: i32,
    rows: i32,
) -> Result<RunningEffect> {
    let mut rng = options
        .seed
        .map(Rng::seeded)
        .unwrap_or_else(Rng::from_entropy);
    let (name, command) = pick_effect(
        options.effect.as_deref(),
        &options.include_effects,
        &options.exclude_effects,
        theme,
        &mut rng,
    )?;
    let config = terminal_config(options, theme, cols, rows);
    let clock = Clock::virtual_with_frame_rate(config.frame_rate);
    let mut ctx = EngineCtx::new(input, config, rng, clock)
        .map_err(|error| anyhow!("EngineCtx::new: {error}"))?;
    let mut effect = command.build_effect();
    effect
        .build(&mut ctx)
        .map_err(|error| anyhow!("effect.build: {error}"))?;
    Ok(RunningEffect { ctx, effect, name })
}

fn effect_names() -> Vec<String> {
    Cli::command()
        .get_subcommands()
        .map(|command| command.get_name().to_owned())
        .collect()
}

fn subcommand_has_long_arg(name: &str, long: &str) -> bool {
    Cli::command().find_subcommand(name).is_some_and(|command| {
        command
            .get_arguments()
            .any(|arg| arg.get_long() == Some(long))
    })
}

fn effect_args(name: &str, palette: Option<&Palette>, bg: [u8; 3]) -> Vec<String> {
    let Some(palette) = palette else {
        if bg == [0, 0, 0] {
            return vec!["ttfx".to_owned(), name.to_owned()];
        }
        return vec![
            "ttfx".to_owned(),
            "--terminal-background-color".to_owned(),
            format_hex(bg),
            name.to_owned(),
        ];
    };
    let mut args = vec![
        "ttfx".to_owned(),
        "--terminal-background-color".to_owned(),
        format_hex(bg),
        name.to_owned(),
    ];
    if name == "colorshift" {
        let stops = palette.colorshift_stops(bg);
        args.push("--gradient-stops".to_owned());
        args.extend(stops.iter().copied().map(format_hex));
        if subcommand_has_long_arg(name, "final-gradient-stops") {
            args.push("--final-gradient-stops".to_owned());
            args.extend(stops.into_iter().map(format_hex));
        }
    } else if subcommand_has_long_arg(name, "final-gradient-stops") {
        let stops = palette.stops(bg);
        args.push("--final-gradient-stops".to_owned());
        args.extend(stops.into_iter().map(format_hex));
    }
    args
}

fn effect_by_name(
    name: &str,
    palette: Option<&Palette>,
    bg: [u8; 3],
) -> Result<ttfx::effects::EffectCommand> {
    let args = effect_args(name, palette, bg);
    match Cli::try_parse_from(&args) {
        Ok(Cli {
            effect: Some(effect),
            ..
        }) => Ok(effect),
        Ok(_) => bail!("no effect in parse of '{name}'"),
        Err(error) => bail!("unknown effect '{name}': {error}"),
    }
}

fn pick_effect(
    requested: Option<&str>,
    include: &[String],
    exclude: &[String],
    theme: &ResolvedTheme,
    rng: &mut Rng,
) -> Result<(String, ttfx::effects::EffectCommand)> {
    let all = effect_names();
    if all.is_empty() {
        bail!("ttfx has no effects");
    }
    let name = match requested {
        None | Some("") | Some("random") => {
            for item in include {
                if !all.contains(item) {
                    bail!("unknown effect in --include-effects: '{item}'");
                }
            }
            for item in exclude {
                if !all.contains(item) {
                    bail!("unknown effect in --exclude-effects: '{item}'");
                }
            }
            let mut names = all;
            if !include.is_empty() {
                names.retain(|name| include.contains(name));
            }
            names.retain(|name| !exclude.contains(name));
            if names.is_empty() {
                bail!("no effects left after include/exclude");
            }
            names[rng.choice_index(names.len())].clone()
        }
        Some(name) => {
            if !all.iter().any(|available| available == name) {
                bail!("unknown effect '{name}' (have: {})", all.join(", "));
            }
            name.to_owned()
        }
    };
    let command = effect_by_name(&name, theme.palette.as_ref(), theme.background)
        .with_context(|| format!("selecting effect '{name}'"))?;
    Ok((name, command))
}

/// ttfx steps and the overlay redraws at this rate.
pub const FRAME_RATE: u32 = 120;

fn terminal_config(
    options: &Options,
    theme: &ResolvedTheme,
    cols: i32,
    rows: i32,
) -> TerminalConfig {
    let terminal_background_color =
        Color::from_hex(&format_hex(theme.background)).expect("formatted RGB hex is valid");
    TerminalConfig {
        frame_rate: i64::from(FRAME_RATE),
        terminal_background_color,
        canvas_width: i64::from(if options.canvas_width > 0 {
            options.canvas_width
        } else {
            cols
        }),
        canvas_height: i64::from(if options.canvas_height > 0 {
            options.canvas_height
        } else {
            rows
        }),
        ignore_terminal_dimensions: true,
        reuse_canvas: options.reuse_canvas,
        no_eol: options.no_eol,
        no_restore_cursor: options.no_restore_cursor,
        anchor_canvas: Anchor::parse(&options.anchor_canvas).unwrap_or(Anchor::C),
        anchor_text: Anchor::parse(&options.anchor_text).unwrap_or(Anchor::C),
        ..TerminalConfig::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme;

    fn sample_palette() -> Palette {
        theme::parse(
            r##"
            mode = "dark"
            background = "#1a1b26"
            foreground = "#a9b1d6"
            bright_foreground = "#c0caf5"
            accent = "#7aa2f7"
            red = "#f7768e"
            orange = "#eb927b"
            yellow = "#e0af68"
            green = "#9ece6a"
            blue = "#7aa2f7"
            magenta = "#ad8ee6"
        "##,
        )
        .unwrap()
    }

    #[test]
    fn every_effect_parses_with_themed_and_unthemed_args() {
        let palette = sample_palette();
        let names = effect_names();
        assert!(!names.is_empty());
        for name in &names {
            effect_by_name(name, None, [0, 0, 0])
                .unwrap_or_else(|e| panic!("unthemed '{name}' failed: {e}"));
            effect_by_name(name, Some(&palette), [0, 0, 0])
                .unwrap_or_else(|e| panic!("themed (black bg) '{name}' failed: {e}"));
            effect_by_name(name, Some(&palette), palette.background)
                .unwrap_or_else(|e| panic!("themed (theme bg) '{name}' failed: {e}"));
        }
    }

    #[test]
    fn builds_expected_args_for_standard_colorshift_and_synthgrid() {
        let palette = sample_palette();

        assert_eq!(effect_args("print", None, [0, 0, 0]), vec!["ttfx", "print"]);
        assert_eq!(
            effect_args("print", Some(&palette), [0, 0, 0]),
            vec![
                "ttfx",
                "--terminal-background-color",
                "#000000",
                "print",
                "--final-gradient-stops",
                "#7aa2f7",
                "#c0caf5",
            ]
        );
        assert_eq!(
            effect_args("colorshift", Some(&palette), palette.background),
            vec![
                "ttfx",
                "--terminal-background-color",
                "#1a1b26",
                "colorshift",
                "--gradient-stops",
                "#f7768e",
                "#eb927b",
                "#e0af68",
                "#9ece6a",
                "#7aa2f7",
                "#ad8ee6",
                "--final-gradient-stops",
                "#f7768e",
                "#eb927b",
                "#e0af68",
                "#9ece6a",
                "#7aa2f7",
                "#ad8ee6",
            ]
        );
        // synthgrid has grid/text gradient flags, not --final-gradient-stops.
        assert_eq!(
            effect_args("synthgrid", Some(&palette), palette.background),
            vec![
                "ttfx",
                "--terminal-background-color",
                "#1a1b26",
                "synthgrid",
            ]
        );
    }
}
